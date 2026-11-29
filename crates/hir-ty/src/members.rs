//! 成员查找：字段、方法（含继承）、构造器、函数式接口的抽象方法。

use base_db::Db;
use hir_def::{
    class_data, class_header, constructor_indices, field_named, methods_named, ClassId, ClassKind,
    FieldId, GenericOwner, MethodId, Modifiers, Name, TypeParamId, Visibility,
};

use crate::{
    lower::{field_ty, method_data, method_sig, this_ty, type_param_bounds},
    subtype::{all_super_tys, find_super, Incompatibility},
    ty::{Subst, Ty},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldCandidate {
    pub id: FieldId,
    /// 按接收者类型代换后的字段类型
    pub ty: Ty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MethodCandidate {
    pub id: MethodId,
    /// 声明该方法的类的类型参数 → 接收者处的实参
    pub subst: Subst,
    /// 只参与可变参数调用阶段（JLS §15.12.2.4）：固定参数阶段仍由同一签名的非可变参数
    /// 接口方法代表，不让这个可变参数声明进入阶段 1/2 干扰返回类型、throws 或产生歧义。
    pub varargs_only: bool,
}

impl MethodCandidate {
    /// 代换后的形参类型。
    pub fn param_tys(&self, db: &dyn Db) -> Vec<Ty> {
        method_sig(db, self.id)
            .params
            .iter()
            .map(|p| p.subst(&self.subst))
            .collect()
    }

    pub fn ret_ty(&self, db: &dyn Db) -> Ty {
        method_sig(db, self.id).ret.subst(&self.subst)
    }
}

/// 在接收者类型及其父类型里找字段。
pub fn lookup_field(db: &dyn Db, receiver: &Ty, name: &str) -> Option<FieldCandidate> {
    for ty in all_super_tys(db, &Subst::capture_receiver(db, receiver)) {
        let Ty::Class(class, args) = &ty else {
            continue;
        };
        if let Some(idx) = field_named(db, *class, name) {
            let id = FieldId { class: *class, idx };
            let subst = Subst::for_member_access(db, *class, args);
            return Some(FieldCandidate {
                id,
                ty: field_ty(db, id).subst(&subst),
            });
        }
    }
    None
}

struct MethodSlot {
    /// 与 `primary.id` 对应的代换后形参类型；`primary` 被取代时同步更新，保持去重索引一致。
    params: Vec<Ty>,
    primary: MethodCandidate,
    /// 同一签名下通过规则 (a) 可继承性（非私有，包私有不跨包边界）与规则 (c) 接口查找阶段的
    /// 可变参数候选（附带 `is_static`），等父类型遍历收集完 `chain_decls` 后再逐个按规则 (b)
    /// 过滤并折叠。
    varargs: Vec<(MethodCandidate, bool)>,
}

/// 接收者类型上名为 `name` 的全部方法（含继承来的重载）。被子类覆写的版本不重复出现；
/// 当最终 `primary` 非可变参数时，同签名下 javac 仍能看见的可变参数声明以 `varargs_only`
/// 形态追加到末尾，只参与可变参数调用阶段。
pub fn lookup_methods(db: &dyn Db, receiver: &Ty, name: &str) -> Vec<MethodCandidate> {
    let mut slots: Vec<MethodSlot> = Vec::new();
    // site 自身及各级父类；算不出 site 时为空，不产生 `varargs_only` 候选
    let chain =
        lookup_site(db, receiver, 0).map_or_else(Vec::new, |site| superclass_chain(db, site));
    // `chain` 上每个同名声明在接收者上代换后的形参：规则 (b) 最后在接收者上比签名用
    let mut chain_decls: Vec<(MethodId, Vec<Ty>)> = Vec::new();
    for ty in all_super_tys(db, &Subst::capture_receiver(db, receiver)) {
        let Ty::Class(class, args) = &ty else {
            continue;
        };
        let indices = methods_named(db, *class, name);
        if indices.is_empty() {
            continue;
        }
        let subst = Subst::for_member_access(db, *class, args);
        for &idx in indices.iter() {
            let id = MethodId { class: *class, idx };
            let Some(method) = method_data(db, id) else {
                continue;
            };
            if non_inherited_interface_method(db, *class, receiver, method.flags) {
                continue;
            }
            let candidate = MethodCandidate {
                id,
                subst: subst.clone(),
                varargs_only: false,
            };
            let params = candidate.param_tys(db);
            if chain.contains(class) {
                chain_decls.push((id, params.clone()));
            }
            let is_varargs = method_sig(db, id).varargs;
            // 规则 (a) 私有方法、跨包的包私有方法不是 site 的成员；规则 (c) 无默认方法且从抽象前缀
            // 不可达的接口不参与
            let eligible_varargs = is_varargs
                && chain.first().is_some_and(|&site| {
                    (match method.flags.visibility() {
                        Visibility::Private => false,
                        Visibility::Package => inherited_within_package(db, *class, &chain),
                        _ => true,
                    }) && !hidden_by_interface_phase(db, *class, site)
                });
            let is_static = method.flags.is_static();
            if let Some(slot) = slots
                .iter_mut()
                .find(|slot| same_signature(db, id, &params, slot.primary.id, &slot.params))
            {
                if eligible_varargs {
                    slot.varargs.push((candidate.clone(), is_static));
                }
                if inherited_wins(db, &slot.primary, &candidate) {
                    slot.primary = candidate;
                    slot.params = params;
                }
                continue;
            }
            let varargs = if eligible_varargs {
                vec![(candidate.clone(), is_static)]
            } else {
                Vec::new()
            };
            slots.push(MethodSlot {
                params,
                primary: candidate,
                varargs,
            });
        }
    }
    let mut res = Vec::with_capacity(slots.len());
    let mut varargs_extras = Vec::new();
    // 规则 (b) 有拿不准的候选：整次查找都不追加 `varargs_only` 候选
    let mut unsettled = false;
    for slot in slots {
        let primary_is_varargs = method_sig(db, slot.primary.id).varargs;
        res.push(slot.primary);
        if primary_is_varargs || slot.varargs.is_empty() {
            continue;
        }
        // 规则 (b)：逐个评估是否被 site 的父类链覆写，存活的可变参数候选按 `inherited_wins`
        // 折叠出最具体的那个（如协变返回类型）。
        let mut best: Option<MethodCandidate> = None;
        for (candidate, is_static) in slot.varargs {
            if !is_static {
                match overridden_in_chain(db, &candidate, &chain, &chain_decls) {
                    Some(true) => continue,
                    Some(false) => {}
                    None => unsettled = true,
                }
            }
            match &mut best {
                Some(existing) if inherited_wins(db, existing, &candidate) => *existing = candidate,
                Some(_) => {}
                None => best = Some(candidate),
            }
        }
        if let Some(mut varargs) = best {
            varargs.varargs_only = true;
            varargs_extras.push(varargs);
        }
    }
    if !unsettled {
        res.extend(varargs_extras);
    }
    res
}

/// javac 查找成员用的 site 类（`Attr.selectSym`）：类型变量经由它唯一的上界查找（JLS §4.4）。
/// 交叉类型（含多个上界的类型变量）在 javac 里是一个没有成员的合成抽象类（JLS §4.9），规则和
/// 它的每个成员类型都不一样，这里不建模：返回 `None`，调用方不产生 `varargs_only` 候选。
fn lookup_site(db: &dyn Db, receiver: &Ty, depth: u32) -> Option<ClassId> {
    match receiver {
        Ty::Class(class, _) => Some(*class),
        // `<T extends U, U extends T>` 这类非法的循环上界
        Ty::TypeParam(param) if depth < 16 => match type_param_bounds(db, *param).as_slice() {
            [bound] => lookup_site(db, bound, depth + 1),
            _ => None,
        },
        _ => None,
    }
}

/// site 自身及各级父类，由近到远（javac `Types.supertype`）；接口没有父类。
fn superclass_chain(db: &dyn Db, site: ClassId) -> Vec<ClassId> {
    let mut chain = Vec::new();
    let mut current = Some(site);
    while let Some(class) = current {
        if chain.contains(&class) {
            break;
        }
        chain.push(class);
        current = hir_def::direct_supers(db, class)
            .iter()
            .copied()
            .find(|sup| class_header(db, *sup).is_some_and(|d| !d.is_interface()));
    }
    chain
}

/// 规则 (a) 的包边界（JLS §8.4.8，javac `Symbol.isInheritedIn`）：包私有方法要成为 site 的成员，
/// 从 site 沿父类链走到声明类之前的每个类都得和声明类在同一个包里（不只是两头）。
fn inherited_within_package(db: &dyn Db, declaring: ClassId, chain: &[ClassId]) -> bool {
    chain.contains(&declaring)
        && chain
            .iter()
            .take_while(|class| **class != declaring)
            .all(|class| same_package(db, *class, declaring))
}

/// 规则 (b)（JLS §8.4.8.1，javac `Resolve.notOverriddenIn`）：`candidate` 在 site 上被覆写了，
/// 就不是 site 的成员。照 `MethodSymbol.implementation` 从 site 沿父类链往上、到 `candidate` 自己的
/// 声明类为止，第一个含覆写者 `m` 的类说了算（同一个类里先取非抽象的），再往上的类不看。
/// `m` 覆写 `candidate` 有两种（`MethodSymbol.overrides`）：
/// - 直接覆写：`m` 所在的类是 `candidate` 声明类的子类型（抽象的也算），签名在 `m` 所在类的声明处比；
/// - 继承来的实现：`m` 不是抽象的，而且是 site 的成员（父类里的私有方法、跨了包的包私有方法不是），
///   签名在 site 类的声明处比：`L<T> extends P<T>` 里 `P.f(T[])` 不覆写 `B.f(Box<String>...)`，
///   接收者是 `L<Box<String>>` 也一样。
///
/// 找到的 `m` 还要在实际接收者上再比一次签名才算遮蔽：`L<T> extends G implements B<T>` 里
/// `G.f(Object[])` 覆写 `B.f(T...)`，但在 `L<String>` 上 `f(Object[])` 不是 `f(String[])` 的子签名。
/// 和声明类无关的抽象重新声明不算覆写，继续往上找。
///
/// 继承来的实现还要求返回类型对得上（`Types.resultSubtype`）。按擦除实现泛型方法是合法的，但
/// `Box f(Box[])` 不覆写 `<T extends Box> T f(T...)`，后者在 site 上仍然可见；选中它以后调用对不对
/// 要看类型推断（把结果当 `Integer` 用是推断冲突），这里报不出来。这种情况返回 `None`，调用方整次
/// 查找都不追加 `varargs_only` 候选，和没有这个机制时一样。
///
/// javac 另外两个条件这里不看：直接覆写的返回类型要兼容，继承来的实现只能覆写抽象方法或默认方法。
/// 签名对上而不满足它们的代码本身编译不过（JLS §8.4.8.3、§8.4.8.4），照旧判成遮蔽。
///
/// 多判遮蔽并不保守：这个候选没了，同一次调用里别的 `varargs_only` 候选可能胜出、换掉返回类型，
/// 所以每一步都要和 javac 一致，对不上的就用上面的 `None`。
fn overridden_in_chain(
    db: &dyn Db,
    candidate: &MethodCandidate,
    chain: &[ClassId],
    chain_decls: &[(MethodId, Vec<Ty>)],
) -> Option<bool> {
    let owner = candidate.id.class;
    let &site = chain.first()?;
    let overrides = |m: MethodId, flags: Modifiers| -> Option<bool> {
        // 从 `view` 看，`m` 是 `candidate` 的子签名时给出两边的返回类型
        let subsignature_at = |view: Ty| -> Option<(Ty, Ty)> {
            let seen = seen_from(db, &view, m)?;
            let overridden = seen_from(db, &view, candidate.id)?;
            let params = overridden.param_tys(db);
            is_subsignature(db, m, &seen.param_tys(db), candidate.id, &params)
                .then(|| (seen.ret_ty(db), overridden.ret_ty(db)))
        };
        if hir_def::is_subclass_of(db, m.class, owner)
            && subsignature_at(this_ty(db, m.class)).is_some()
        {
            return Some(true);
        }
        let member_of_site = match flags.visibility() {
            Visibility::Private => m.class == site,
            Visibility::Package => inherited_within_package(db, m.class, chain),
            _ => true,
        };
        if flags.is_abstract() || !member_of_site {
            return Some(false);
        }
        let Some((ret, overridden)) = subsignature_at(this_ty(db, site)) else {
            return Some(false);
        };
        // 两边都是泛型方法时类型参数不同名，编译器已经保证返回类型兼容，不比
        if method_sig(db, m).n_type_params == 0
            && result_certainly_not_subtype(db, &ret, &overridden)
        {
            return None;
        }
        Some(true)
    };
    for &class in chain.iter().take_while(|class| **class != owner) {
        let mut overriders = Vec::new();
        for decl in chain_decls.iter().filter(|(m, _)| m.class == class) {
            let Some(method) = method_data(db, decl.0) else {
                continue;
            };
            if overrides(decl.0, method.flags)? {
                overriders.push((decl, method.flags.is_abstract()));
            }
        }
        let found = overriders
            .iter()
            .find(|(_, is_abstract)| !is_abstract)
            .or(overriders.first());
        if let Some(((m, params), _)) = found {
            let site_params = candidate.param_tys(db);
            return Some(is_subsignature(db, *m, params, candidate.id, &site_params));
        }
    }
    Some(false)
}

/// 从类型 `view` 看到的 `method`（javac `Types.memberType`）；`view` 不是声明类的子类型时没有。
fn seen_from(db: &dyn Db, view: &Ty, method: MethodId) -> Option<MethodCandidate> {
    let subst = Subst::for_receiver(db, &find_super(db, view, method.class)?);
    Some(MethodCandidate {
        id: method,
        subst,
        varargs_only: false,
    })
}

/// `ret` 类型的值不能当 `overridden` 类型返回（javac `Types.resultSubtype` 不成立；未经检查的转换算
/// 成立，所以原始类型不下结论）。不查类的层次结构是否可靠：误判成不能，调用方只是不追加候选。
fn result_certainly_not_subtype(db: &dyn Db, ret: &Ty, overridden: &Ty) -> bool {
    // 具体类型不是任何类型变量的子类型。原始类型也一样，而下面的判断对原始类型不下结论，所以先看
    matches!(
        (ret, overridden),
        (Ty::Class(..) | Ty::Array(_), Ty::TypeParam(_))
    ) || Incompatibility::new(db, &|_| true, &|_| true).not_assignable(ret, overridden)
}

/// `m` 的签名是不是 `other` 的子签名（JLS §8.4.2，javac `Types.isSubSignature`）：两边相同，或者
/// `m` 的形参等于 `other` 形参的擦除。擦除只有这一个方向，`m` 自己不擦除：`f(Box<Integer>[])`
/// 不是 `f(Box<String>[])` 的子签名。
fn is_subsignature(
    db: &dyn Db,
    m: MethodId,
    params: &[Ty],
    other: MethodId,
    other_params: &[Ty],
) -> bool {
    same_signature(db, m, params, other, other_params)
        || (method_sig(db, m).n_type_params == 0
            && params
                .iter()
                .cloned()
                .eq(other_params.iter().map(|p| p.erasure(db))))
}

/// 接口自身是否声明了任意默认方法（非抽象、非静态、非私有）。
/// 读取完整 [`class_data`] 以确保方法修饰符改动会触发重新计算。
fn interface_declares_default_method(db: &dyn Db, iface: ClassId) -> bool {
    class_data(db, iface).is_some_and(|data| {
        data.is_interface()
            && data.methods.iter().any(|m| {
                !m.is_constructor
                    && !m.flags.is_abstract()
                    && !m.flags.is_static()
                    && m.flags.visibility() != Visibility::Private
            })
    })
}

/// 类型是否属于 javac `InterfaceLookupPhase` 的抽象前缀：接口、枚举或抽象类
/// （`record` 与匿名类都是具体类）。
fn in_abstract_prefix(header: &hir_def::ClassHeader) -> bool {
    header.is_interface()
        || header.kind == ClassKind::Enum
        || (header.kind == ClassKind::Class && header.flags.is_abstract())
}

/// `iface` 是否从 `receiver` 父类链的抽象前缀可达：从 `receiver` 沿父类向上走到第一个
/// 不属于抽象前缀的类之前，若某个被访问类的直接父接口 `I` 满足 `I == iface` 或 `I <: iface`，
/// 则可达。
fn reachable_from_abstract_prefix(db: &dyn Db, receiver: ClassId, iface: ClassId) -> bool {
    let mut visited = Vec::new();
    let mut current = Some(receiver);
    while let Some(class) = current {
        if visited.contains(&class) {
            break;
        }
        let Some(header) = class_header(db, class) else {
            break;
        };
        if !in_abstract_prefix(&header) {
            break;
        }
        visited.push(class);
        let mut superclass = None;
        for &sup in hir_def::direct_supers(db, class).iter() {
            if class_header(db, sup).is_some_and(|d| d.is_interface()) {
                if hir_def::is_subclass_of(db, sup, iface) {
                    return true;
                }
            } else if superclass.is_none() {
                superclass = Some(sup);
            }
        }
        current = superclass;
    }
    false
}

/// 规则 (c)（javac `InterfaceLookupPhase`）：`declaring` 是无默认方法的接口且从 site
/// 父类链的抽象前缀不可达时，该接口上的可变参数方法不作为 `varargs_only` 候选。
fn hidden_by_interface_phase(db: &dyn Db, declaring: ClassId, site: ClassId) -> bool {
    class_header(db, declaring).is_some_and(|d| d.is_interface())
        && !interface_declares_default_method(db, declaring)
        && !reachable_from_abstract_prefix(db, site, declaring)
}

/// 两个方法在代换接收者类型参数后的签名是否覆写等价（JLS §8.4.4）。
///
/// 泛型方法需要先把两边的类型参数一一对应起来，并且声明的上界也相同（`Container` 的
/// `<S> S getSPI(Class<S>)` 覆写接口里的同一个方法，两边的 `S` 是不同的类型参数）。
/// 同一个类里的是重载，不是覆写。
fn same_signature(
    db: &dyn Db,
    id: MethodId,
    params: &[Ty],
    other: MethodId,
    other_params: &[Ty],
) -> bool {
    if other_params == params {
        return true;
    }
    let n_type_params = method_sig(db, id).n_type_params;
    if n_type_params == 0
        || other.class == id.class
        || method_sig(db, other).n_type_params != n_type_params
    {
        return false;
    }
    let mut renamed = Subst::empty();
    for idx in 0..n_type_params {
        renamed.insert(
            TypeParamId {
                owner: GenericOwner::Method(id),
                idx,
            },
            Ty::TypeParam(TypeParamId {
                owner: GenericOwner::Method(other),
                idx,
            }),
        );
    }
    // class 文件里没写上界的类型参数记着 `Object`，和源码里的空上界一样
    let object = Ty::object(db);
    let bounds = |method: MethodId, idx: u32| -> Vec<Ty> {
        let param = TypeParamId {
            owner: GenericOwner::Method(method),
            idx,
        };
        type_param_bounds(db, param)
            .iter()
            .filter(|b| **b != object)
            .map(|b| b.subst(&renamed))
            .collect()
    };
    let bounds_match = (0..n_type_params).all(|idx| bounds(id, idx) == bounds(other, idx));
    bounds_match
        && params
            .iter()
            .map(|p| p.subst(&renamed))
            .eq(other_params.iter().cloned())
}

/// 接口的静态方法与私有方法都不会被实现类或子接口继承（JLS §8.4.8、§9.4.1）：只有接收者
/// 就是这个接口本身时才算它的成员（`Map.of()` 可以，`HashMap.of()` 不行；接口内私有方法
/// 也不参与子接口的去重）。
fn non_inherited_interface_method(
    db: &dyn Db,
    class: ClassId,
    receiver: &Ty,
    flags: Modifiers,
) -> bool {
    (flags.is_static() || flags.visibility() == Visibility::Private)
        && receiver.as_class() != Some(class)
        && class_header(db, class).is_some_and(|d| d.is_interface())
}

/// 同一个签名的方法后找到的 `found` 是否取代先找到的 `existing`。
///
/// 父类的方法压过接口的（见 [`class_method_wins`]）；两个都来自接口时取返回类型更具体的那个
/// （JLS §9.4.1.3）：AWS SDK 的 `PutObjectRequest.Builder` 从 `S3Request.Builder` 继承
/// `S3Request build()`，又从 `SdkBuilder<Builder, PutObjectRequest>` 继承 `PutObjectRequest build()`，
/// 调用得到的是后者。
fn inherited_wins(db: &dyn Db, existing: &MethodCandidate, found: &MethodCandidate) -> bool {
    if class_method_wins(db, existing.id.class, found.id.class) {
        return true;
    }
    let is_interface = |class: ClassId| class_header(db, class).is_some_and(|d| d.is_interface());
    // 先找到的声明在后者的子接口里：它覆写了后者（`Node.OfPrimitive` 的 `T_SPLITR spliterator()`
    // 覆写 `Node` 的 `Spliterator<T> spliterator()`）
    if !is_interface(existing.id.class)
        || !is_interface(found.id.class)
        || hir_def::is_subclass_of(db, existing.id.class, found.id.class)
    {
        return false;
    }
    let existing_ret = existing.ret_ty(db);
    let found_ret = found.ret_ty(db);
    found_ret != existing_ret
        && !found_ret.contains_unknown()
        && !existing_ret.contains_unknown()
        && !matches!(existing_ret, Ty::TypeParam(_))
        && crate::subtype::is_subtype(db, &found_ret, &existing_ret)
}

/// 同一个签名先在接口里、后在父类里找到时，父类的方法才是继承下来的那个（JLS §8.4.8）：
/// `ClassSymbol` 同时从 `Symbol` 继承 `Type asType()`、从 `TypeElement` 继承 `TypeMirror asType()`，
/// 调用得到的是前者。`Object` 的方法不算（接口里重新声明的 `equals` 等保留接口的版本）。
fn class_method_wins(db: &dyn Db, existing: ClassId, found: ClassId) -> bool {
    let is_interface = |class: ClassId| class_header(db, class).is_some_and(|d| d.is_interface());
    is_interface(existing) && !is_interface(found) && found.binary_name(db) != "java/lang/Object"
}

pub fn constructors(db: &dyn Db, class: ClassId, subst: &Subst) -> Vec<MethodCandidate> {
    constructor_indices(db, class)
        .iter()
        .map(|&idx| MethodCandidate {
            id: MethodId { class, idx },
            subst: subst.clone(),
            varargs_only: false,
        })
        .collect()
}

/// 接收者类型上所有可见的字段（子类的同名字段遮蔽父类的）。
pub fn all_fields(db: &dyn Db, receiver: &Ty) -> Vec<FieldCandidate> {
    let mut res: Vec<FieldCandidate> = Vec::new();
    let mut seen: Vec<Name> = Vec::new();
    for ty in all_super_tys(db, &Subst::capture_receiver(db, receiver)) {
        let Ty::Class(class, args) = &ty else {
            continue;
        };
        let Some(data) = class_data(db, *class) else {
            continue;
        };
        let subst = Subst::for_member_access(db, *class, args);
        for (idx, field) in data.fields.iter().enumerate() {
            if seen.contains(&field.name) {
                continue;
            }
            seen.push(field.name.clone());
            let id = FieldId {
                class: *class,
                idx: idx as u32,
            };
            res.push(FieldCandidate {
                id,
                ty: field_ty(db, id).subst(&subst),
            });
        }
    }
    res
}

/// 接收者类型上所有的方法（不含构造器），覆写关系已去重。
pub fn all_methods(db: &dyn Db, receiver: &Ty) -> Vec<MethodCandidate> {
    let mut res: Vec<MethodCandidate> = Vec::new();
    let mut seen: Vec<((Name, Vec<Ty>), usize)> = Vec::new();
    for ty in all_super_tys(db, &Subst::capture_receiver(db, receiver)) {
        let Ty::Class(class, args) = &ty else {
            continue;
        };
        let Some(data) = class_data(db, *class) else {
            continue;
        };
        let subst = Subst::for_member_access(db, *class, args);
        for (idx, method) in data.methods.iter().enumerate() {
            if method.is_constructor
                || (data.is_interface()
                    && method.flags.is_static()
                    && receiver.as_class() != Some(*class))
            {
                continue;
            }
            let candidate = MethodCandidate {
                id: MethodId {
                    class: *class,
                    idx: idx as u32,
                },
                subst: subst.clone(),
                varargs_only: false,
            };
            let key = (method.name.clone(), candidate.param_tys(db));
            if let Some((_, at)) = seen.iter().find(|(k, _)| *k == key) {
                if inherited_wins(db, &res[*at], &candidate) {
                    res[*at] = candidate;
                }
                continue;
            }
            seen.push((key, res.len()));
            res.push(candidate);
        }
    }
    res
}

const OBJECT_METHODS: &[(&str, usize)] = &[("equals", 1), ("hashCode", 0), ("toString", 0)];

/// 函数式接口的那个唯一的抽象方法（JLS §9.8）。
pub fn functional_method(db: &dyn Db, ty: &Ty) -> Option<MethodCandidate> {
    let class = ty.as_class()?;
    let id = functional_method_id(db, base_db::workspace(db), class)?;
    // 声明它的接口在 `ty` 的父类型里的样子给出类型实参
    let args: Option<std::sync::Arc<[Ty]>> = match ty {
        Ty::Class(_, args) if id.class == class => Some(args.clone()),
        _ => all_super_tys(db, ty).into_iter().find_map(|sup| match sup {
            Ty::Class(c, args) if c == id.class => Some(args),
            _ => None,
        }),
    };
    let args = args.as_deref().unwrap_or(&[]);
    Some(MethodCandidate {
        id,
        subst: Subst::for_class(db, id.class, args),
        varargs_only: false,
    })
}

/// 接口（按类判断，和类型实参无关）的那个唯一的抽象方法。
///
/// 按类缓存，并且只看各个接口的签名：用到 lambda 的体依赖它，而不是接口和它的父接口的全部签名。
#[salsa::tracked]
fn functional_method_id(db: &dyn Db, _ws: base_db::Workspace, class: ClassId) -> Option<MethodId> {
    let data = class_data(db, class)?;
    if data.kind != ClassKind::Interface {
        return None;
    }

    let mut found: Option<MethodId> = None;
    let mut found_key: Option<(Name, usize)> = None;
    // 被 default 方法实现掉的抽象方法不算
    let mut implemented: Vec<(Name, usize)> = Vec::new();

    let all_supers = hir_def::all_supers(db, class);
    let supers = std::iter::once(class).chain(all_supers.iter().copied());
    for sup_class in supers {
        let Some(sup_data) = class_data(db, sup_class) else {
            continue;
        };
        if !sup_data.is_interface() {
            continue;
        }
        for (idx, method) in sup_data.methods.iter().enumerate() {
            let key = (method.name.clone(), method.params.len());
            if method.flags.is_static() {
                continue;
            }
            if !method.flags.is_abstract() {
                implemented.push(key);
                continue;
            }
            if OBJECT_METHODS.contains(&(method.name.as_str(), method.params.len()))
                || implemented.contains(&key)
            {
                continue;
            }
            match &found_key {
                Some(existing) if *existing == key => {}
                Some(_) => return None,
                None => {
                    found_key = Some(key);
                    found = Some(MethodId {
                        class: sup_class,
                        idx: idx as u32,
                    });
                }
            }
        }
    }
    found
}

/// 成员是否可以从 `from_class`（及其所在的包）访问。`from_class` 为 `None` 时只看得见 public。
pub fn is_accessible(
    db: &dyn Db,
    flags: Modifiers,
    declaring_class: ClassId,
    from_class: Option<ClassId>,
) -> bool {
    use hir_def::Visibility;
    let Some(from) = from_class else {
        return flags.visibility() == Visibility::Public;
    };
    match flags.visibility() {
        Visibility::Public => true,
        Visibility::Private => outermost_class(db, declaring_class) == outermost_class(db, from),
        Visibility::Package => same_package(db, declaring_class, from),
        Visibility::Protected => {
            same_package(db, declaring_class, from)
                || hir_def::is_subclass_of(db, from, declaring_class)
                || hir_def::is_subclass_of(db, outermost_class(db, from), declaring_class)
        }
    }
}

/// 通过类型为 `receiver` 的表达式访问实例成员时的可访问性。在 [`is_accessible`] 之上多一条
/// protected 的规则（JLS 6.6.2.1）：不在同一个包里时，只能通过"访问发生处的类或其子类"
/// 类型的表达式访问——`Object.clone()` 不能在任意对象上调用。
pub fn is_accessible_via(
    db: &dyn Db,
    flags: Modifiers,
    declaring_class: ClassId,
    from_class: Option<ClassId>,
    receiver: &Ty,
) -> bool {
    if !is_accessible(db, flags, declaring_class, from_class) {
        return false;
    }
    let (Some(from), Ty::Class(receiver, _)) = (from_class, receiver) else {
        return true;
    };
    if flags.visibility() != hir_def::Visibility::Protected
        || flags.is_static()
        || same_package(db, declaring_class, from)
    {
        return true;
    }
    let outer = outermost_class(db, from);
    [from, outer]
        .into_iter()
        .any(|class| *receiver == class || hir_def::is_subclass_of(db, *receiver, class))
}

fn same_package(db: &dyn Db, a: ClassId, b: ClassId) -> bool {
    let a = a.binary_name(db);
    let b = b.binary_name(db);
    a.rsplit_once('/').map(|(p, _)| p) == b.rsplit_once('/').map(|(p, _)| p)
}

fn outermost_class(db: &dyn Db, class: ClassId) -> ClassId {
    hir_def::outermost_class(db, class)
}
