//! Errors that only come from another version of a library.
//!
//! A type that a library class or another module names is the first copy of the class in the workspace. The
//! module that uses it can compile against another one, and then an error says what the other copy lacks.
//! Such an error is checked again with the copies that the module sees ([`hir::Platform::with_own_copies`]) and
//! dropped when it is gone. Nothing is added or changed, and nothing but this file and the queries below
//! sees a type with the copies exchanged: what they are kept under is not what other queries ask for.

use std::sync::Arc;

use base_db::{Db, SourceFile};
use rustc_hash::{FxHashMap, FxHashSet};
use syntax::{ast, AstNode, SyntaxKind, SyntaxNode, TextRange};

use crate::{view::View, BodyChecks, BodyInLang, Diagnostic, DiagnosticCode, Groups, Severity};

/// Errors with their ranges, relative to the member of the body or in the file.
type Found = Vec<(TextRange, DiagnosticCode)>;

/// `error` is gone: `around`, the statement or the declaration it is in, has only errors that were `found` at
/// first too.
fn is_gone(
    again: &Found,
    error: (TextRange, DiagnosticCode),
    around: TextRange,
    found: impl Fn(&(TextRange, DiagnosticCode)) -> bool,
) -> bool {
    let mut errors = (again.iter()).filter(|(range, _)| around.contains_range(*range));
    errors.all(|again| {
        *again != error && (is_checked_warning(again.1) || (again.0 != error.0 && found(again)))
    })
}

type Errors = FxHashSet<(TextRange, DiagnosticCode)>;

/// `found`, the diagnostics of `file`, without the errors that only come from another version of a library.
pub fn without_version_errors(
    db: &dyn Db,
    file: SourceFile,
    mut found: Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    let gone = version_errors(db, file, &found);
    found.retain(|d| !gone.contains(&(d.range, d.code)));
    found
}

/// The errors in `found`, the diagnostics of `file`, that only come from another version of a library.
pub fn version_errors(db: &dyn Db, file: SourceFile, found: &[Diagnostic]) -> Found {
    let Some(mut check) = SecondCheck::new(db, file, found) else {
        return Vec::new();
    };
    let gone = found.iter().filter(|d| check.clears(d));
    gone.map(|d| (d.range, d.code)).collect()
}

/// Checks errors of one file again.
struct SecondCheck<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    root: SyntaxNode,
    bodies: Vec<(hir::BodyId, SyntaxNode)>,
    /// All errors of the file
    all: Errors,
    rest: Option<Arc<Found>>,
    known: Known<'db>,
}

impl<'db> SecondCheck<'db> {
    /// `None` when nothing in `found` can only come from another version.
    fn new(db: &'db dyn Db, file: SourceFile, found: &[Diagnostic]) -> Option<SecondCheck<'db>> {
        if !found.iter().any(is_suspect)
            || !hir::Platform::with_own_copies(db, file).has_seat()
            || !base_db::parse(db, file).errors().is_empty()
        {
            return None;
        }
        let errors = found.iter().filter(|d| is_checked(d));
        Some(SecondCheck {
            db,
            file,
            root: base_db::parse(db, file).syntax_node(),
            bodies: crate::file_bodies_syntax(db, file).to_vec(),
            all: errors.map(|d| (d.range, d.code)).collect(),
            rest: None,
            known: Known::new(db, file),
        })
    }

    /// `d` is gone in the second check, and that check could tell.
    fn clears(&mut self, d: &Diagnostic) -> bool {
        if !is_suspect(d) {
            return false;
        }
        let (db, file) = (self.db, self.file);
        let around = surroundings(&self.root, d.range);
        // These say what the classes above the declaration have
        let on_declaration = matches!(
            d.code,
            DiagnosticCode::InvalidOverride | DiagnosticCode::MissingImplementation
        );
        let body = self
            .bodies
            .iter()
            .find(|(_, node)| node.text_range().contains_range(d.range));
        let Some((body, node)) = body else {
            // The only ones here that depend on a declaration elsewhere and that the second check repeats
            if !on_declaration {
                return false;
            }
            let rest = self
                .rest
                .get_or_insert_with(|| rest_again(db, file, base_db::lang()));
            return is_gone(rest, (d.range, d.code), around, |error| {
                self.all.contains(error)
            }) && self.known.around(&self.root, None, d.range);
        };
        let body = *body;
        let Some(key) = hir::body_key(db, body) else {
            return false;
        };
        // Many files have these, few of them because of another copy
        if d.code == DiagnosticCode::DeprecatedUsage && !uses_another_copy(db, file, body, around) {
            return false;
        }
        // Typing makes these, and checking the whole body again for each edit costs more than this
        if d.code == DiagnosticCode::UnresolvedMethod && self.is_missing(body, d.range) {
            return false;
        }
        let key = crate::body_in_lang(db, key, base_db::lang());
        let start = hir::body_member(node).text_range().start();
        let member = |range: TextRange| range.checked_sub(start);
        let (Some(range), Some(around)) = (member(d.range), member(around)) else {
            return false;
        };
        // Other checks look at the whole file, and the second one does not repeat them
        let only_in_bodies = on_declaration
            || matches!(
                d.code,
                DiagnosticCode::UnresolvedMethod
                    | DiagnosticCode::ArgumentMismatch
                    | DiagnosticCode::AmbiguousCall
                    | DiagnosticCode::TypeMismatch
            );
        if !only_in_bodies {
            let BodyChecks::Found(first) = crate::body_full(db, key) else {
                return false;
            };
            if !errors(&first).contains(&(range, d.code)) {
                return false;
            }
        }
        let Some(again) = body_again(db, key) else {
            return false;
        };
        let found = |(range, code): &_| self.all.contains(&(*range + start, *code));
        is_gone(again, (range, d.code), around, found)
            && self.known.around(&self.root, Some(body), d.range)
    }

    /// The method called at `name` is missing in the class that the module sees too: this file says what class
    /// that is, and the module sees the same copy of it and of all classes above it.
    fn is_missing(&self, body: hir::BodyId, name: TextRange) -> bool {
        let at = self.root.covering_element(name);
        let call = at.ancestors().find_map(ast::MethodCall::cast);
        let call = call.filter(|call| {
            (call.name_ref()).is_some_and(|called| called.syntax().text_range() == name)
        });
        call.and_then(|call| self.written_class(&hir::infer(self.db, body), &call.receiver()?))
            .is_some_and(|class| sees_hierarchy(self.db, self.file, class))
    }

    /// The class of `expr` when it is written in this file. `None` for all that depends on a member of another
    /// class, which can have another type in another version: a call, `var`, the parameter of a lambda.
    fn written_class(
        &self,
        result: &hir::InferenceResult,
        expr: &ast::Expr,
    ) -> Option<hir::ClassId> {
        let inferred = || result.type_of(expr.syntax().text_range())?.as_class();
        match expr {
            ast::Expr::ParenExpr(it) => self.written_class(result, &it.expr()?),
            ast::Expr::Literal(_) | ast::Expr::CastExpr(_) => inferred(),
            ast::Expr::NewExpr(it) if it.qualifier().is_none() && it.body().is_none() => inferred(),
            ast::Expr::NameExpr(it) => {
                match result.resolution(it.name_ref()?.syntax().text_range())? {
                    hir::Resolution::Class(class) => Some(*class),
                    hir::Resolution::Field(field)
                        if hir::class_source_file(self.db, field.class) == Some(self.file) =>
                    {
                        hir::field_ty(self.db, *field).as_class()
                    }
                    hir::Resolution::Local(id) => {
                        let local = result.local(*id);
                        let has_type = matches!(
                            local.kind,
                            hir::LocalKind::Param
                                | hir::LocalKind::Local
                                | hir::LocalKind::CatchParam
                                | hir::LocalKind::Resource
                                | hir::LocalKind::ForeachVar
                        );
                        let decl = self.root.covering_element(result.local_decl_range(*id));
                        let mut nodes = decl.ancestors().filter(|_| has_type);
                        let ty =
                            nodes.find_map(|node| node.children().find_map(ast::Type::cast))?;
                        // Not the same for `var`, which names no class
                        let written = hir::Semantics::new(self.db).resolve_type(self.file, &ty);
                        (local.ty.as_class()).filter(|class| written.as_class() == Some(*class))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// An error that another version of a library can cause. The names that a file writes are looked up in its
/// own module already.
fn is_suspect(d: &Diagnostic) -> bool {
    is_checked(d)
        && !matches!(
            d.code,
            DiagnosticCode::UnresolvedName | DiagnosticCode::UnresolvedType
        )
}

/// The errors, and the two warnings that say something about a member of a library class.
fn is_checked(d: &Diagnostic) -> bool {
    d.severity == Severity::Error || is_checked_warning(d.code)
}

fn is_checked_warning(code: DiagnosticCode) -> bool {
    matches!(
        code,
        DiagnosticCode::SuspiciousCall | DiagnosticCode::DeprecatedUsage
    )
}

/// An expression in `around` has a type, or names a member of a class, that is or extends one that the module of `file` does not see.
fn uses_another_copy(db: &dyn Db, file: SourceFile, body: hir::BodyId, around: TextRange) -> bool {
    let result = hir::infer(db, body);
    let types = result
        .expr_types()
        .filter_map(|(range, ty)| Some((range, ty.as_class()?)));
    let owners = result
        .resolutions()
        .filter_map(|(range, resolution)| match resolution {
            hir::Resolution::Method(method) => Some((range, method.class)),
            hir::Resolution::Field(field) => Some((range, field.class)),
            _ => None,
        });
    let mut classes = types.chain(owners);
    classes.any(|(range, class)| around.contains_range(range) && !sees_hierarchy(db, file, class))
}

/// The module of `file` sees `class` and all classes above it.
fn sees_hierarchy(db: &dyn Db, file: SourceFile, class: hir::ClassId) -> bool {
    let supers = hir::all_supers(db, class);
    sees(db, file, class) && supers.iter().all(|sup| sees(db, file, *sup))
}

/// `class` is declared in `file`, or is the copy that its module sees.
fn sees(db: &dyn Db, file: SourceFile, class: hir::ClassId) -> bool {
    hir::lookup_class_from(db, Some(file), &class.binary_name(db)) == Some(class)
        || hir::class_source_file(db, class) == Some(file)
}

/// The statement, or else the member with its body, that `range` is in.
fn surroundings(root: &SyntaxNode, range: TextRange) -> TextRange {
    let at = root.covering_element(range);
    let nodes = at.ancestors();
    nodes
        .take_while(|node| ast::ClassBody::cast(node.clone()).is_none())
        .find(|node| ast::Stmt::can_cast(node.kind()) || ast::Member::can_cast(node.kind()))
        .map_or(range, |node| node.text_range())
}

/// Which declarations the module of `file` sees completely, in the copies that it compiles against. Next to a
/// class that it lacks, the checks accept everything, and javac rejects the code.
struct Known<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    platform: hir::Platform,
    classes: FxHashMap<hir::ClassId, bool>,
    methods: FxHashMap<(hir::MethodId, bool), bool>,
}

impl<'db> Known<'db> {
    fn new(db: &'db dyn Db, file: SourceFile) -> Known<'db> {
        Known {
            db,
            file,
            platform: hir::Platform::with_own_copies(db, file),
            classes: FxHashMap::default(),
            methods: FxHashMap::default(),
        }
    }

    /// The module sees `class` and all that its declaration leads to: the classes above it, their type arguments
    /// and the bounds of the type parameters.
    fn class(&mut self, class: hir::ClassId) -> bool {
        if let Some(&known) = self.classes.get(&class) {
            return known;
        }
        let mut seen = FxHashSet::from_iter([class]);
        let mut queue = vec![class];
        let mut known = true;
        while let Some(class) = queue.pop().filter(|_| known) {
            known = sees(self.db, self.file, class) && crate::hierarchy_is_resolved(self.db, class);
            let mut visit = |ty: &hir::Ty| {
                known &= each_class(ty, &mut |class| {
                    if seen.insert(class) {
                        queue.push(class);
                    }
                    true
                });
            };
            let supertypes = hir::class_supertypes_from(self.db, self.platform, class);
            supertypes.iter().for_each(&mut visit);
            let params = hir::class_header(self.db, class).map_or(0, |data| data.type_params.len());
            for idx in 0..params as u32 {
                let owner = hir::GenericOwner::Class(class);
                let param = hir::TypeParamId { owner, idx };
                let bounds = hir::type_param_bounds_from(self.db, self.platform, param);
                bounds.iter().for_each(&mut visit);
            }
        }
        self.classes.insert(class, known);
        known
    }

    fn ty(&mut self, ty: &hir::Ty) -> bool {
        each_class(ty, &mut |class| self.class(class))
    }

    fn tys(&mut self, tys: &[hir::Ty]) -> bool {
        tys.iter().all(|ty| self.ty(ty))
    }

    /// The classes in the signature of `method` and, when the code has a lambda or a method reference (a
    /// `function`), in those of the methods that one given to it is compared with.
    fn method(&mut self, method: hir::MethodId, function: bool) -> bool {
        if let Some(&known) = self.methods.get(&(method, function)) {
            return known;
        }
        let (db, platform) = (self.db, self.platform);
        let sig = hir::method_sig_from(db, platform, method);
        let params = if function { &sig.params[..] } else { &[] };
        let mut implemented =
            (params.iter()).filter_map(|ty| hir::functional_method(db, platform, ty));
        let known = self.signature(method, &sig)
            && implemented.all(|method| {
                let sig = hir::method_sig_from(db, platform, method.id);
                self.signature(method.id, &sig)
            });
        self.methods.insert((method, function), known);
        known
    }

    fn signature(&mut self, method: hir::MethodId, sig: &hir::MethodSig) -> bool {
        self.tys(&sig.params)
            && self.ty(&sig.ret)
            && self.tys(&sig.throws)
            && (0..sig.n_type_params).all(|idx| {
                let owner = hir::GenericOwner::Method(method);
                let param = hir::TypeParamId { owner, idx };
                let bounds = hir::type_param_bounds_from(self.db, self.platform, param);
                self.tys(&bounds)
            })
    }

    /// The module sees every class that the code around `range` can lead javac to: the types and the owners of
    /// members in it with their members of a name that it mentions. Java names no other member itself than
    /// constructors (`super()`) and abstract methods (`close()`, what a lambda or a class implements).
    fn around(&mut self, root: &SyntaxNode, body: Option<hir::BodyId>, range: TextRange) -> bool {
        let mut at = root.covering_element(surroundings(root, range));
        // What an expression around a lambda, an anonymous class or a `switch` means decides about its body
        while let Some(outer) = at
            .ancestors()
            .skip(1)
            .find(|node| ast::Expr::can_cast(node.kind()))
        {
            at = root.covering_element(surroundings(root, outer.text_range()));
        }
        let Some(node) = at.ancestors().next() else {
            return false;
        };
        let names: FxHashSet<hir::Name> = node
            .descendants_with_tokens()
            .filter(|token| token.kind() == SyntaxKind::IDENT)
            .map(|token| hir::Name::from(token.to_string()))
            .collect();
        let function = node.descendants().any(|node| {
            ast::LambdaExpr::can_cast(node.kind()) || ast::MethodRef::can_cast(node.kind())
        });
        let sema = hir::Semantics::of_files_with_own_copies(self.db);
        let mut tys: Vec<hir::Ty> = Vec::new();
        let mut classes: Vec<hir::ClassId> = node
            .ancestors()
            .filter_map(|node| self.declared_class(&node, body))
            .collect();
        if let Some(body) = body {
            let result = sema.infer(body);
            let inside = |range: &TextRange| node.text_range().contains_range(*range);
            let types = result.expr_types().filter(|(range, _)| inside(range));
            tys.extend(types.map(|(_, ty)| ty.clone()));
            let members = result.resolutions().filter(|(range, _)| inside(range));
            classes.extend(members.filter_map(|(_, member)| match member {
                hir::Resolution::Method(method) => Some(method.class),
                hir::Resolution::Field(field) => Some(field.class),
                hir::Resolution::Class(class) => Some(*class),
                _ => None,
            }));
            let calls = result.calls().filter(|(range, _)| inside(range));
            classes.extend(calls.flat_map(|(_, call)| call.candidates.iter().map(|c| c.id.class)));
        }
        let mut add = |class| {
            classes.push(class);
            true
        };
        // A written name without a class has an error of its own
        for ty in node.descendants().filter_map(ast::Type::cast) {
            each_class(&sema.resolve_type(self.file, &ty), &mut add);
        }
        if !tys.iter().all(|ty| each_class(ty, &mut add)) {
            return false;
        }
        let mut seen = FxHashSet::default();
        classes.retain(|class| seen.insert(*class));
        (classes.into_iter())
            .all(|class| self.class(class) && self.members(class, &names, function))
    }

    /// The signatures of what `class` has under `names`, of its constructors and of all methods named like an
    /// abstract one.
    fn members(
        &mut self,
        class: hir::ClassId,
        names: &FxHashSet<hir::Name>,
        function: bool,
    ) -> bool {
        let supers = hir::all_supers_from(self.db, self.platform, class);
        let classes: Vec<_> = std::iter::once(class)
            .chain(supers.iter().copied())
            .filter_map(|class| Some((class, hir::class_data(self.db, class)?)))
            .collect();
        let methods = || classes.iter().flat_map(|(_, data)| data.methods.iter());
        let implicit: FxHashSet<&hir::Name> = methods()
            .filter(|method| method.flags.is_abstract())
            .map(|method| &method.name)
            .collect();
        classes.iter().all(|(class, data)| {
            let class = *class;
            let mut methods = data.methods.iter().zip(0..).filter(|(method, _)| {
                let name = &method.name;
                method.is_constructor || names.contains(name) || implicit.contains(name)
            });
            let mut fields =
                (data.fields.iter().zip(0..)).filter(|(field, _)| names.contains(&field.name));
            methods.all(|(_, idx)| self.method(hir::MethodId { class, idx }, function))
                && fields.all(|(_, idx)| {
                    let field = hir::FieldId { class, idx };
                    self.ty(&hir::field_ty_from(self.db, self.platform, field))
                })
        })
    }

    /// The class that `node` declares, or the one that an anonymous class extends.
    fn declared_class(&self, node: &SyntaxNode, body: Option<hir::BodyId>) -> Option<hir::ClassId> {
        if let Some(decl) = ast::TypeDecl::cast(node.clone()) {
            return hir::Semantics::new(self.db).class_of_decl(self.file, &decl);
        }
        let new = ast::NewExpr::cast(node.clone()).filter(|new| new.body().is_some())?;
        let sema = hir::Semantics::of_files_with_own_copies(self.db);
        let result = sema.infer(body?);
        result.type_of(new.syntax().text_range())?.as_class()
    }
}

/// Whether `visit` accepts every class that `ty` names, and all of them are resolved.
fn each_class(ty: &hir::Ty, visit: &mut dyn FnMut(hir::ClassId) -> bool) -> bool {
    match ty {
        hir::Ty::Unknown => false,
        hir::Ty::Class(class, args) => visit(*class) && args.iter().all(|ty| each_class(ty, visit)),
        hir::Ty::Array(element) => each_class(element, visit),
        hir::Ty::Intersection(parts) => parts.iter().all(|ty| each_class(ty, visit)),
        hir::Ty::Wildcard(hir::Wildcard::Extends(bound) | hir::Wildcard::Super(bound)) => {
            each_class(bound, visit)
        }
        hir::Ty::Wildcard(hir::Wildcard::Capture { upper, lower, .. }) => {
            each_class(upper, visit) && lower.as_ref().is_none_or(|lower| each_class(lower, visit))
        }
        _ => true,
    }
}

/// The errors of one body with the copies that its module sees, see [`crate::body_full`]. `None` when the
/// tree of the body cannot hold them.
#[salsa::tracked(returns(ref), lru = 256)]
fn body_again<'db>(db: &'db dyn Db, key: BodyInLang<'db>) -> Option<Arc<Found>> {
    crate::with_lang(key.lang(db), || {
        let tree = hir::body_tree(db, key.body(db))?;
        let member = tree.member_range();
        let view = View::body_with_own_copies(db, tree)?;
        let mut groups = Groups::default();
        crate::full_groups(&view, &mut groups);
        let mut again = errors(&groups);
        for (range, _) in &mut again {
            if !member.contains_range(*range) {
                return None;
            }
            *range -= member.start();
        }
        Some(Arc::new(again))
    })
}

/// The errors outside of the bodies of `file` with the copies that its module sees.
#[salsa::tracked(returns(clone), lru = 64)]
fn rest_again(db: &dyn Db, file: SourceFile, lang: base_db::Lang) -> Arc<Found> {
    crate::with_lang(lang, || {
        let view = View::rest_with_own_copies(db, file);
        let mut groups = Groups::default();
        crate::full_groups(&view, &mut groups);
        Arc::new(errors(&groups))
    })
}

fn errors(groups: &Groups) -> Found {
    let errors = groups.all().filter(|d| is_checked(d));
    errors.map(|d| (d.range, d.code)).collect()
}
