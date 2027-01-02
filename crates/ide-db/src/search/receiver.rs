//! 查找引用时，不推断方法体就认出或排除一部分同名的地方。
//!
//! 推断以整个方法体为单位，而同名的调用大多属于不相干的类。这里只看接收者声明的类型：那个类
//! （连同父类型）里的同名方法都和目标无关，这处就不会是引用。只有名字的来源唯一、类型不靠实参
//! 就能确定时才下结论，其余（`var`、返回类型不同的重载等）一律交给推断。
//! 字段和类的名字指向什么不看这处的实参，声明齐全、推断又一定走得到的地方直接就知道。
//! 不看实参个数：参数个数对不上的调用仍然要能找到，改签名时正需要它们。

use base_db::{Db, SourceFile};
use hir::{
    all_super_tys, field_flags, field_ty_from, file_scope, inherited_field, is_accessible,
    lookup_field, lookup_methods, lower_type, method_data, method_flags, method_sig_from,
    methods_named, resolve_qualified_class_from, resolve_simple_type, resolve_type_path, this_ty,
    BodyId, ClassId, Definition, FieldCandidate, GenericOwner, InheritedField, MethodCandidate,
    MethodId, Modifiers, Platform, Semantics, Ty, TypeNs, Visibility,
};
use rustc_hash::FxHashMap;
use syntax::{
    ast::{self, AstNode},
    SyntaxKind, SyntaxNode, TextRange,
};

use super::{is_library_file, own_class, Target};

pub(super) struct ReceiverFilter<'a> {
    db: &'a dyn Db,
    file: SourceFile,
    platform: Platform,
    /// 紧凑源文件的隐式类
    implicit: Option<ClassId>,
    name: &'a str,
    target: &'a Target,
    /// 类里（含继承来的）有没有算作目标的方法
    classes: FxHashMap<ClassId, bool>,
    /// 最近一次查过的成员，和其中声明的变量（含局部类的字段）
    variables: Option<(SyntaxNode, FxHashMap<String, Vec<SyntaxNode>>)>,
    /// The target is not a method of `Object`, which every class has
    calls: bool,
    types: FxHashMap<(SyntaxKind, TextRange), Option<Typed>>,
}

/// The type of an expression. When not `exact`, only its class is certain: type arguments decide which of
/// several inherited methods stays, so the methods of such a type are not looked up with them.
#[derive(Clone)]
struct Typed {
    ty: Ty,
    exact: bool,
}

/// What a name refers to, as far as the declarations tell.
pub(super) enum Decision {
    Other,
    Is(Definition),
    Unsure,
}

enum Named {
    Local(ast::Type),
    Field(FieldCandidate),
    Class(ClassId),
}

/// 一处简单名对应的局部变量。
enum Local {
    None,
    Typed(ast::Type),
    Unsure,
}

impl<'a> ReceiverFilter<'a> {
    /// 一处也判断不了时为 `None`。
    pub(super) fn new(
        sema: &Semantics<'a>,
        db: &'a dyn Db,
        file: SourceFile,
        target: &'a Target,
        name: &'a str,
    ) -> Option<Self> {
        // 库源码可能和 class 文件的版本不同，推断用的签名不一定是源码里写的
        if !matches!(
            target.def,
            Definition::Method(_) | Definition::Field(_) | Definition::Class(_)
        ) || is_library_file(db, file)
        {
            return None;
        }
        let mut res = Self {
            db,
            file,
            platform: Platform::of_file(db, file),
            implicit: sema.implicit_class(file),
            name,
            target,
            classes: FxHashMap::default(),
            variables: None,
            calls: true,
            types: FxHashMap::default(),
        };
        // 和 `Object` 的方法在同一条覆写链上时，每个类都有它
        match Ty::object(db, res.platform) {
            Ty::Class(object, _) => res.calls = !res.has_target(object),
            _ => res.calls = false,
        }
        Some(res)
    }

    pub(super) fn decide(&mut self, sema: &Semantics<'_>, name_ref: &ast::NameRef) -> Decision {
        self.decision(sema, name_ref).unwrap_or(Decision::Unsure)
    }

    fn decision(&mut self, sema: &Semantics<'_>, name_ref: &ast::NameRef) -> Option<Decision> {
        let parent = name_ref.syntax().parent()?;
        match parent.kind() {
            SyntaxKind::METHOD_CALL | SyntaxKind::METHOD_REF if self.calls => {
                (!self.may_refer(sema, name_ref)).then_some(Decision::Other)
            }
            SyntaxKind::CLASS_TYPE => {
                let new = ast::NewExpr::cast(parent.parent()?)?;
                if new.qualifier().is_some() {
                    return None;
                }
                // an outer class that cannot be told may have a member class of this name
                self.enclosing_classes(sema, name_ref.syntax())?;
                let segments = ast::ClassType::cast(parent)?.segments();
                let scope = sema.type_scope(self.file, name_ref.syntax());
                let TypeNs::Class(class) = resolve_type_path(self.db, &scope, &segments)? else {
                    return None;
                };
                // which constructor it is depends on the arguments
                let member = !matches!(self.target.def, Definition::Class(_))
                    && own_class(&self.target.def) == Some(class);
                (!member).then_some(Decision::Is(Definition::Class(class)))
            }
            SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS => {
                // annotations and case labels have rules of their own
                let special = name_ref.syntax().ancestors().any(|node| {
                    matches!(
                        node.kind(),
                        SyntaxKind::ANNOTATION | SyntaxKind::SWITCH_LABEL
                    )
                });
                if special {
                    return None;
                }
                // Names in a class that is declared twice do not resolve: the second one's members have no
                // body, and its initializer blocks are taken for those of the first.
                if matches!(
                    sema.body_of(self.file, name_ref.syntax())?,
                    BodyId::Initializer { .. }
                ) {
                    return None;
                }
                let enclosing = self.enclosing_classes(sema, name_ref.syntax())?;
                let def = if parent.kind() == SyntaxKind::NAME_EXPR {
                    match self.named(sema, &enclosing, name_ref)? {
                        Named::Local(_) => return Some(Decision::Other),
                        Named::Field(field) => Definition::Field(field.id),
                        Named::Class(class) => Definition::Class(class),
                    }
                } else {
                    let receiver = ast::FieldAccess::cast(parent)?.receiver()?;
                    let owner = self.expr_ty(sema, &enclosing, &receiver, 0)?;
                    match self.field(&enclosing, &owner.ty, &name_ref.text())? {
                        Some(field) => Definition::Field(field.id),
                        None if matches!(self.target.def, Definition::Class(_)) => return None,
                        None => return Some(Decision::Other),
                    }
                };
                (!self.target.matches(self.db, &def) || surely_inferred(name_ref.syntax()))
                    .then_some(Decision::Is(def))
            }
            _ => None,
        }
    }

    /// The field `name` of `owner`; the outer `None` when a member type of that name may take its place.
    fn field(
        &self,
        enclosing: &[ClassId],
        owner: &Ty,
        name: &str,
    ) -> Option<Option<FieldCandidate>> {
        let db = self.db;
        let Some(field) = lookup_field(db, self.platform, owner, name) else {
            return Some(None);
        };
        // 访问不到的字段让位给同名的成员类型
        let flags = field_flags(db, field.id)?;
        enclosing
            .iter()
            .all(|&from| is_accessible(db, flags, field.id.class, Some(from)))
            .then_some(Some(field))
    }

    /// `false` 表示这个名字肯定不指向目标。
    fn may_refer(&mut self, sema: &Semantics<'_>, name_ref: &ast::NameRef) -> bool {
        self.receiver_classes(sema, name_ref)
            .is_none_or(|classes| classes.into_iter().any(|class| self.has_target(class)))
    }

    /// 到哪些类里找这个方法；说不准时为 `None`。
    fn receiver_classes(
        &mut self,
        sema: &Semantics<'_>,
        name_ref: &ast::NameRef,
    ) -> Option<Vec<ClassId>> {
        let parent = name_ref.syntax().parent()?;
        let enclosing = self.enclosing_classes(sema, name_ref.syntax())?;
        let ty = if let Some(call) = ast::MethodCall::cast(parent.clone()) {
            match call.receiver() {
                Some(receiver) => self.expr_ty(sema, &enclosing, &receiver, 0)?.ty,
                None => {
                    let mut classes = enclosing;
                    classes.extend(self.imported_from(self.name)?);
                    return Some(classes);
                }
            }
        } else {
            let method_ref = ast::MethodRef::cast(parent)?;
            match (method_ref.receiver_expr(), method_ref.receiver_type()) {
                (Some(receiver), None) => self.expr_ty(sema, &enclosing, &receiver, 0)?.ty,
                (None, Some(ty)) => sema.resolve_type(self.file, &ty),
                _ => return None,
            }
        };
        match ty {
            Ty::Class(class, _) => Some(vec![class]),
            _ => None,
        }
    }

    fn has_target(&mut self, class: ClassId) -> bool {
        if let Some(&known) = self.classes.get(&class) {
            return known;
        }
        let db = self.db;
        // 和推断查找成员时走的是同一组父类型
        let known = all_super_tys(db, self.platform, &Ty::class(class))
            .iter()
            .filter_map(Ty::as_class)
            .any(|class| {
                methods_named(db, class, self.name).iter().any(|&idx| {
                    self.target
                        .matches(db, &Definition::Method(MethodId { class, idx }))
                })
            });
        self.classes.insert(class, known);
        known
    }

    /// The classes whose static member `name` the file imports; `None` when one is not found.
    fn imported_from(&self, name: &str) -> Option<Vec<ClassId>> {
        file_scope(self.db, self.file)
            .static_imports()
            .filter_map(|import| {
                let (last, prefix) = import.segments.split_last()?;
                let class = match import.is_on_demand {
                    true => &import.segments[..],
                    false if last == name => prefix,
                    false => return None,
                };
                Some(resolve_qualified_class_from(
                    self.db,
                    self.platform,
                    Some(self.file),
                    class,
                ))
            })
            .collect()
    }

    /// 外围各层类，由内到外；有一层认不出来（`outer.new Inner() {}` 等）时为 `None`。
    fn enclosing_classes(&self, sema: &Semantics<'_>, node: &SyntaxNode) -> Option<Vec<ClassId>> {
        let mut res = Vec::new();
        for ancestor in node.ancestors() {
            let class = if ancestor.kind() == SyntaxKind::CLASS_BODY {
                if ancestor
                    .parent()
                    .is_some_and(|p| ast::TypeDecl::can_cast(p.kind()))
                {
                    continue;
                }
                sema.anonymous_class_of_body(self.file, &ancestor)?
            } else if let Some(decl) = ast::TypeDecl::cast(ancestor) {
                sema.class_of_decl(self.file, &decl)
                    .or_else(|| sema.local_class_of_decl(self.file, &decl))?
            } else {
                continue;
            };
            res.push(class);
        }
        res.extend(self.implicit);
        (!res.is_empty()).then_some(res)
    }

    /// 表达式的类型，类名作限定符时是那个类；说不准，或者不是类时为 `None`。
    fn expr_ty(
        &mut self,
        sema: &Semantics<'_>,
        enclosing: &[ClassId],
        expr: &ast::Expr,
        depth: u32,
    ) -> Option<Typed> {
        if depth > 64 {
            return None;
        }
        // 很长的链式调用里每一环都可能同名，不能每次都从头走一遍
        let key = (expr.syntax().kind(), expr.syntax().text_range());
        if let Some(known) = self.types.get(&key) {
            return known.clone();
        }
        let res = self
            .compute_expr_ty(sema, enclosing, expr, depth)
            .filter(|typed| matches!(typed.ty, Ty::Class(..)));
        self.types.insert(key, res.clone());
        res
    }

    fn compute_expr_ty(
        &mut self,
        sema: &Semantics<'_>,
        enclosing: &[ClassId],
        expr: &ast::Expr,
        depth: u32,
    ) -> Option<Typed> {
        let db = self.db;
        Some(match expr {
            ast::Expr::NameExpr(it) => known(self.name_ty(sema, enclosing, &it.name_ref()?)?),
            ast::Expr::ThisExpr(it) if it.qualifier().is_none() => {
                known(this_ty(db, *enclosing.first()?))
            }
            ast::Expr::ParenExpr(it) => {
                let inner = it.expr()?;
                // `(Foo).bar`: a class is not a value
                if let ast::Expr::NameExpr(name) = &inner {
                    if let Named::Class(_) = self.named(sema, enclosing, &name.name_ref()?)? {
                        return None;
                    }
                }
                self.expr_ty(sema, enclosing, &inner, depth + 1)?
            }
            ast::Expr::NewExpr(it) if it.qualifier().is_none() && it.body().is_none() => {
                self.written(sema, &it.ty()?)?
            }
            ast::Expr::CastExpr(it) => self.written(sema, &it.ty()?)?,
            ast::Expr::FieldAccess(it) => {
                let owner = self.expr_ty(sema, enclosing, &it.receiver()?, depth + 1)?;
                let field = self.field(enclosing, &owner.ty, &it.name_ref()?.text())??;
                match owner.exact {
                    true => known(field.ty),
                    false => declared(field_ty_from(db, self.platform, field.id))?,
                }
            }
            ast::Expr::MethodCall(it) => {
                let name = it.name_ref()?.text();
                it.arg_list()?;
                match it.receiver() {
                    // `getClass()` 的返回类型跟着接收者变（JLS §4.3.2）
                    _ if name == "getClass" => return None,
                    Some(receiver) => {
                        let owner = self.expr_ty(sema, enclosing, &receiver, depth + 1)?;
                        match owner.exact {
                            true => self.return_ty(&lookup_methods(
                                db,
                                self.platform,
                                &owner.ty,
                                &name,
                            ))?,
                            false => self.any_return_ty(&[owner.ty.as_class()?], &name, false)?,
                        }
                    }
                    None => match self.enclosing_methods(enclosing, &name)? {
                        methods if !methods.is_empty() => self.return_ty(&methods)?,
                        _ => self.any_return_ty(&self.imported_from(&name)?, &name, true)?,
                    },
                }
            }
            _ => return None,
        })
    }

    /// 不带限定的调用在由内到外第一个有这个名字的方法的类里找，都没有时为空。里面有继承不到的方法时说不准。
    fn enclosing_methods(&self, enclosing: &[ClassId], name: &str) -> Option<Vec<MethodCandidate>> {
        let db = self.db;
        let found = enclosing.iter().find_map(|&class| {
            let ty = this_ty(db, class);
            let found = lookup_methods(db, self.platform, &ty, name);
            if found.is_empty() {
                return None;
            }
            let inherited = found.iter().all(|method| {
                let visibility = method_flags(db, method.id).map(|flags| flags.visibility());
                method.id.class == class
                    || !matches!(visibility, Some(Visibility::Private | Visibility::Package))
            });
            Some((inherited && known(ty).exact).then_some(found))
        });
        found.unwrap_or_else(|| Some(Vec::new()))
    }

    /// 不管选中哪个重载、传什么实参都一样的返回类型。
    fn return_ty(&self, methods: &[MethodCandidate]) -> Option<Typed> {
        same_class(methods.iter().map(|method| {
            let ty = method.ret_ty(self.db, self.platform);
            let has_params = !method_data(self.db, method.id)?.params.is_empty();
            // 实参要做未经检查的转换时，返回类型会被擦除（JLS §15.12.2.6）
            let erasable = has_params && matches!(&ty, Ty::Class(_, args) if !args.is_empty());
            let typed = known(ty);
            Some(Typed {
                exact: typed.exact
                    && !erasable
                    && !typed.ty.mentions_params_of(GenericOwner::Method(method.id)),
                ..typed
            })
        }))
    }

    /// The return type when it does not matter which method called `name` is meant, overridden ones included.
    fn any_return_ty(&self, classes: &[ClassId], name: &str, imported: bool) -> Option<Typed> {
        let db = self.db;
        let supers = classes
            .iter()
            .flat_map(|&class| all_super_tys(db, self.platform, &Ty::class(class)).to_vec());
        let methods = supers.filter_map(|ty| ty.as_class()).flat_map(|class| {
            let found = methods_named(db, class, name);
            found.into_iter().map(move |idx| MethodId { class, idx })
        });
        same_class(methods.map(|id| {
            // others are not imported, whatever the class is
            if imported && !method_flags(db, id).is_some_and(importable) {
                return None;
            }
            declared(method_sig_from(db, self.platform, id).ret.clone())
        }))
    }

    /// A type as written in a cast or after `new`.
    fn written(&self, sema: &Semantics<'_>, ty: &ast::Type) -> Option<Typed> {
        let resolved = sema.resolve_type(self.file, ty);
        let generic = !matches!(this_ty(self.db, resolved.as_class()?), Ty::Class(_, args) if args.is_empty());
        // the arguments of a diamond are inferred, and those of an outer class do not tell them
        let complete = matches!(ty, ast::Type::ClassType(ty)
            if ty.type_arg_list().is_some_and(|list| list.args().next().is_some()));
        let typed = known(resolved);
        Some(Typed {
            exact: typed.exact && (complete || !generic),
            ..typed
        })
    }

    fn name_ty(
        &mut self,
        sema: &Semantics<'_>,
        enclosing: &[ClassId],
        name_ref: &ast::NameRef,
    ) -> Option<Ty> {
        Some(match self.named(sema, enclosing, name_ref)? {
            Named::Local(ty) => {
                if lower_type(&ty).is_var() {
                    return None;
                }
                let ty = sema.resolve_type(self.file, &ty);
                let lombok = matches!(ty, Ty::Class(class, _)
                    if matches!(class.binary_name(self.db).as_str(), "lombok/val" | "lombok/var"));
                return (!lombok).then_some(ty);
            }
            Named::Field(field) => {
                // inference takes the type from the innermost class that has the field as a member
                let owners = enclosing.iter().filter(|&&class| {
                    all_super_tys(self.db, self.platform, &Ty::class(class))
                        .iter()
                        .any(|ty| ty.as_class() == Some(field.id.class))
                });
                if owners.count() > 1 {
                    return None;
                }
                field.ty
            }
            Named::Class(class) => Ty::class(class),
        })
    }

    /// The variable or class that a simple name means, in the order of inference.
    fn named(
        &mut self,
        sema: &Semantics<'_>,
        enclosing: &[ClassId],
        name_ref: &ast::NameRef,
    ) -> Option<Named> {
        let db = self.db;
        let name = name_ref.text();
        // the parameters of a compact constructor are not written
        let compact = name_ref.syntax().ancestors().any(|node| {
            ast::ConstructorDecl::cast(node).is_some_and(|it| it.param_list().is_none())
        });
        if compact {
            return None;
        }
        match self.local(name_ref) {
            Local::Unsure => return None,
            Local::Typed(ty) => return Some(Named::Local(ty)),
            Local::None => {}
        }
        for &class in enclosing {
            match inherited_field(db, self.platform, &this_ty(db, class), &name) {
                InheritedField::One(field) => return Some(Named::Field(field)),
                InheritedField::Ambiguous => return None,
                InheritedField::None => {}
            }
        }
        if let Some(field) = self.imported_field(&name)? {
            return Some(Named::Field(field));
        }
        match resolve_simple_type(db, &sema.type_scope(self.file, name_ref.syntax()), &name)? {
            TypeNs::Class(class) => Some(Named::Class(class)),
            TypeNs::TypeParam(_) => None,
        }
    }

    /// The field `name` that the file imports; the outer `None` when it may be one of several.
    fn imported_field(&self, name: &str) -> Option<Option<FieldCandidate>> {
        let db = self.db;
        let mut res: Option<FieldCandidate> = None;
        for class in self.imported_from(name)? {
            match inherited_field(db, self.platform, &Ty::class(class), name) {
                InheritedField::One(field) => {
                    let flags = field_flags(db, field.id)?;
                    if !importable(flags) || res.as_ref().is_some_and(|other| other.id != field.id)
                    {
                        return None;
                    }
                    res = Some(field);
                }
                InheritedField::Ambiguous => return None,
                InheritedField::None => {}
            }
        }
        Some(res)
    }

    fn local(&mut self, name_ref: &ast::NameRef) -> Local {
        let node = name_ref.syntax();
        let Some(member) = node
            .ancestors()
            .filter(|n| Semantics::is_body_candidate(n.kind()))
            .last()
        else {
            return Local::None;
        };
        if self.variables.as_ref().is_none_or(|(at, _)| *at != member) {
            let variables = variables(&member);
            self.variables = Some((member, variables));
        }
        let (_, variables) = self.variables.as_ref().unwrap();
        let mut res = Local::None;
        let declarations = variables
            .get(name_ref.text().as_str())
            .map_or(&[][..], Vec::as_slice);
        // 同名的声明很多时，逐个看不如直接推断
        if declarations.len() > 8 {
            return Local::Unsure;
        }
        for declaration in declarations {
            match visible_local(declaration, node) {
                // 里层的声明在后面
                Local::Typed(ty) => res = Local::Typed(ty),
                Local::Unsure => return Local::Unsure,
                Local::None => {}
            }
        }
        res
    }
}

/// Whether inference surely comes to this expression. It leaves out some places, most of them in code that
/// does not compile, so only those known to be visited count.
fn surely_inferred(node: &SyntaxNode) -> bool {
    use SyntaxKind::*;
    let parents = node.ancestors().skip(1);
    node.ancestors().zip(parents).all(|(child, parent)| {
        let child = child.kind();
        match parent.kind() {
            // not the qualifier, nor the default value of an annotation element
            NEW_EXPR => matches!(child, ARG_LIST | CLASS_BODY),
            EXPLICIT_CONSTRUCTOR_CALL => child == ARG_LIST,
            ARRAY_CREATION_EXPR => matches!(child, DIM_EXPR | ARRAY_INITIALIZER),
            METHOD_DECL | CONSTRUCTOR_DECL => child == BLOCK,
            // `int[] a = {{b}}`
            ARRAY_INITIALIZER => child != ARRAY_INITIALIZER,
            METHOD_CALL => parent.children().any(|it| it.kind() == ARG_LIST),
            // the body of a lambda that does not fit its parameter
            LAMBDA_EXPR => false,
            COMPILATION_UNIT | CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL
            | ANNOTATION_TYPE_DECL | CLASS_BODY | ENUM_CONSTANT | FIELD_DECL
            | INITIALIZER_BLOCK | VARIABLE_DECLARATOR | BLOCK | LOCAL_VAR_DECL | EXPR_STMT
            | IF_STMT | WHILE_STMT | DO_WHILE_STMT | FOR_STMT | FOR_INIT | FOR_UPDATE
            | FOREACH_STMT | RETURN_STMT | THROW_STMT | YIELD_STMT | ASSERT_STMT
            | SYNCHRONIZED_STMT | TRY_STMT | RESOURCE_LIST | RESOURCE | CATCH_CLAUSE
            | FINALLY_CLAUSE | SWITCH_STMT | SWITCH_EXPR | SWITCH_BLOCK | SWITCH_CASE
            | LABELED_STMT | NAME_EXPR | PAREN_EXPR | FIELD_ACCESS | ARG_LIST | DIM_EXPR
            | ARRAY_ACCESS | UNARY_EXPR | POSTFIX_EXPR | BINARY_EXPR | ASSIGN_EXPR
            | CONDITIONAL_EXPR | INSTANCEOF_EXPR | CAST_EXPR | METHOD_REF => true,
            _ => false,
        }
    })
}

/// A type that inference sees the same way, unless it captures a wildcard or infers the rest.
fn known(ty: Ty) -> Typed {
    let open =
        matches!(&ty, Ty::Class(_, args) if args.iter().any(|arg| matches!(arg, Ty::Wildcard(_))));
    Typed {
        exact: !open && !ty.contains_unknown(),
        ty,
    }
}

/// The type when all have the same class; `None` when there is none.
fn same_class(types: impl Iterator<Item = Option<Typed>>) -> Option<Typed> {
    let mut res: Option<Typed> = None;
    for typed in types {
        let typed = typed?;
        let class = typed.ty.as_class()?;
        res = Some(match res {
            None => typed,
            Some(other) if other.ty == typed.ty => Typed {
                exact: other.exact && typed.exact,
                ty: typed.ty,
            },
            Some(other) if other.ty.as_class() == Some(class) => Typed {
                ty: Ty::class(class),
                exact: false,
            },
            Some(_) => return None,
        });
    }
    res
}

/// Whether a static import surely brings in a member with these flags.
fn importable(flags: Modifiers) -> bool {
    flags.is_static()
        && !matches!(
            flags.visibility(),
            Visibility::Private | Visibility::Package
        )
}

/// A declared type seen without the type arguments of its owner.
fn declared(ty: Ty) -> Option<Typed> {
    let Ty::Class(class, args) = ty else {
        return None;
    };
    Some(Typed {
        exact: args.is_empty(),
        ty: Ty::class(class),
    })
}

/// 名字节点 `name` 声明的变量在 `node` 处是否可见。模式变量、资源、局部类的字段等作用域另有规则的
/// 一律算说不准，`Foo a[]`、`Foo... a` 的类型不是写出来的那个，也一样。
fn visible_local(name: &SyntaxNode, node: &SyntaxNode) -> Local {
    let Some(parent) = name.parent() else {
        return Local::Unsure;
    };
    let array = parent
        .children_with_tokens()
        .filter_map(|child| child.into_token())
        .any(|token| matches!(token.kind(), SyntaxKind::L_BRACK | SyntaxKind::ELLIPSIS));
    let (ty, scope) = if let Some(param) = ast::Param::cast(parent.clone()) {
        let list = parent.parent();
        let scope = parent.ancestors().skip(1).find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::METHOD_DECL
                    | SyntaxKind::CONSTRUCTOR_DECL
                    | SyntaxKind::LAMBDA_EXPR
                    | SyntaxKind::CATCH_CLAUSE
                    | SyntaxKind::FOREACH_STMT
            ) || ast::TypeDecl::can_cast(n.kind())
        });
        let scope = match scope {
            Some(scope) if ast::TypeDecl::can_cast(scope.kind()) => return Local::Unsure,
            // 循环变量在被遍历的表达式里还不可见
            Some(scope) => match ast::ForeachStmt::cast(scope.clone()) {
                Some(foreach) => foreach.body().map(|body| body.syntax().clone()),
                None => Some(scope),
            },
            None => None,
        };
        // 接收者形参（`Foo this`）没有名字，后面形参的下标因此对不上
        let unnamed = list
            .into_iter()
            .flat_map(|list| list.children().filter_map(ast::Param::cast))
            .any(|param| param.name().is_none());
        (param.ty().filter(|_| !unnamed), scope)
    } else if parent.kind() == SyntaxKind::VARIABLE_DECLARATOR {
        let Some(declaration) = parent.parent() else {
            return Local::Unsure;
        };
        let scope = match declaration.parent() {
            _ if declaration.kind() != SyntaxKind::LOCAL_VAR_DECL => None,
            Some(block) if block.kind() == SyntaxKind::BLOCK => Some(block),
            Some(init) if init.kind() == SyntaxKind::FOR_INIT => init.parent(),
            _ => None,
        };
        let ty = declaration.children().find_map(ast::Type::cast);
        (ty, scope)
    } else {
        return Local::Unsure;
    };
    let Some(scope) = scope else {
        return Local::Unsure;
    };
    // 推断先算初始化式，再登记变量
    if parent.text_range().end() > node.text_range().start()
        || !scope.text_range().contains_range(node.text_range())
    {
        return Local::None;
    }
    // 中间隔着局部类、匿名类的类体时，它的字段可能盖住这个变量
    let crosses_class = node
        .ancestors()
        .take_while(|n| *n != scope)
        .any(|n| n.kind() == SyntaxKind::CLASS_BODY);
    match ty {
        Some(ty) if !crosses_class && !array && !matches!(ty, ast::Type::UnionType(_)) => {
            Local::Typed(ty)
        }
        _ => Local::Unsure,
    }
}

fn variables(member: &SyntaxNode) -> FxHashMap<String, Vec<SyntaxNode>> {
    let mut res: FxHashMap<String, Vec<SyntaxNode>> = FxHashMap::default();
    // 深度优先遍历绿树，只有声明名字需要带父指针的语法节点。
    // 用显式栈避免深层表达式耗尽调用栈。
    let green = member.green();
    let mut stack = vec![green.children()];
    let mut offset = member.text_range().start();
    while let Some(children) = stack.last_mut() {
        let Some(child) = children.next() else {
            stack.pop();
            continue;
        };
        let syntax::NodeOrToken::Node(node) = child else {
            offset += child.text_len();
            continue;
        };
        stack.push(node.children());
        if SyntaxKind::from_u16(node.kind().0) != SyntaxKind::NAME || node.text_len() == 0.into() {
            continue;
        }
        let range = syntax::TextRange::at(offset, node.text_len());
        let Some(name) = member
            .covering_element(range)
            .ancestors()
            .find_map(ast::Name::cast)
        else {
            continue;
        };
        let declares_variable = name.syntax().parent().is_some_and(|parent| {
            !ast::TypeDecl::can_cast(parent.kind())
                && !matches!(
                    parent.kind(),
                    SyntaxKind::METHOD_DECL
                        | SyntaxKind::CONSTRUCTOR_DECL
                        | SyntaxKind::LABELED_STMT
                        | SyntaxKind::TYPE_PARAM
                )
        });
        if declares_variable {
            res.entry(name.text().to_string())
                .or_default()
                .push(name.syntax().clone());
        }
    }
    res
}
