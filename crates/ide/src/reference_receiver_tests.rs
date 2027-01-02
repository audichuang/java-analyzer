//! 查找方法引用时按接收者类型排除不相干的调用：该找到的一处不少。

use base_db::{Db, WindowScope};
use ide_db::record_executions;
use test_fixture::fixture;

use crate::{
    references::{self, ReferenceItem},
    usage_cache::UsageCache,
    FilePosition,
};

fn find(db: &dyn Db, position: FilePosition) -> Vec<ReferenceItem> {
    references::find_all_refs_cached(
        db,
        WindowScope::All,
        &UsageCache::default(),
        position,
        false,
        false,
    )
    .unwrap()
}

/// 光标处声明的引用正好是标了 `/*R*/` 的那些；返回推断了几个方法体。
fn check(source: &str) -> usize {
    const MARK: &str = "/*R*/";
    let fx = fixture(source);
    let (_, file_id, offset) = fx.position();
    let position = FilePosition { file_id, offset };
    let (refs, executions) = record_executions(&fx.db, || find(&fx.db, position));
    let mut found: Vec<_> = refs
        .iter()
        .map(|r| (r.file_id, usize::from(r.range.start())))
        .collect();
    found.sort();
    let mut expected: Vec<_> = fx
        .files
        .iter()
        .flat_map(|file| {
            let text: &str = file.source.text(&fx.db);
            text.match_indices(MARK)
                .map(|(at, _)| (file.file_id, at + MARK.len()))
                .collect::<Vec<_>>()
        })
        .collect();
    expected.sort();
    assert_eq!(found, expected);
    executions.count("infer_tracked")
}

#[test]
fn a_private_field_of_a_superclass_does_not_hide_a_static_import_or_a_type() {
    check(
        r#"
//- /p/Consts.java
package p;
public class Consts { public static final Base SHARED = new Base(); public static Base make() { return new Base(); } }
class Base { String g$0et() { return ""; } }
class Other { String get() { return ""; } Base make() { return null; } }
class Hide { private Other SHARED; private Other Consts; }
//- /p/Use.java
package p;
import static p.Consts.SHARED;
class Use extends Hide { String m() { return SHARED./*R*/get() + Consts.make()./*R*/get(); } }
"#,
    );
}

#[test]
fn a_package_private_field_of_another_package_is_not_inherited() {
    check(
        r#"
//- /q/Hide.java
package q;
public class Hide { Other item; }
class Other { public String get() { return ""; } }
//- /p/Use.java
package p;
class Base { String g$0et() { return ""; } }
class Outer { Base item; class In extends q.Hide { String m() { return item./*R*/get(); } } }
"#,
    );
}

#[test]
fn an_interface_constant_is_found_past_a_private_superclass_field() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { String g$0et() { return ""; } }
class Other { String get() { return ""; } }
class Hide { private Other item; }
interface Items { Base item = new Base(); }
class Use extends Hide implements Items { String m() { return item./*R*/get(); } }
"#,
    );
}

#[test]
fn a_member_class_hides_names_of_the_enclosing_class() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { String g$0et() { return ""; } }
class Other { String get() { return ""; } }
class Outer {
    Other item; Base both;
    class In { Base item; String m() { return item./*R*/get() + Outer.this.item.get() + both./*R*/get(); } }
    class Own extends Other { String m() { return get() + this.get(); } }
    class Sub extends Base { String m() { return /*R*/get() + this./*R*/get() + super./*R*/get(); } }
}
"#,
    );
}

#[test]
fn default_methods_and_overrides_up_and_down_the_hierarchy() {
    check(
        r#"
//- /p/Use.java
package p;
interface Named { default String g$0et() { return ""; } default Named self() { return this; } }
class Base implements Named {}
class Sub extends Base { public String get() { return ""; } }
class Other { String get() { return ""; } }
class Use {
    String m(Named n, Base b, Sub s, Other o) { return n./*R*/get() + b./*R*/get() + s./*R*/get() + o.get() + s.self()./*R*/get(); }
    String anon() { return new Named() { String x() { return /*R*/get(); } }./*R*/get(); }
}
"#,
    );
}

#[test]
fn generic_and_raw_receivers() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { String g$0et() { return ""; } }
class Sub extends Base {}
class Other { String get() { return ""; } }
class Box<T extends Base> { T item; T item() { return item; } <U extends Base> U same(U u) { return u; } String m() { return item./*R*/get() + item()./*R*/get() + same(item)./*R*/get(); } }
class Use {
    String m(Box<Sub> box, Box raw, java.util.List<Base> list, java.util.List<Other> others) {
        return box.item./*R*/get() + box.item()./*R*/get() + raw.item()./*R*/get() + raw.item./*R*/get() + list.get(0)./*R*/get() + others.get(0).get();
    }
    String diamond() { return new Box<>().item()./*R*/get() + new Box<Sub>().item()./*R*/get(); }
}
"#,
    );
}

#[test]
fn variables_patterns_and_lambda_parameters_shadow_fields() {
    check(
        r#"
//- /p/Use.java
package p;
interface Fn<A> { String run(A a); }
class Base { String g$0et() { return ""; } }
class Other { String get() { return ""; } }
class Use {
    Other v; Base f;
    String local() { { Base v = new Base(); v./*R*/get(); } return v.get(); }
    String inferred() { var v = new Base(); var w = f; return v./*R*/get() + w./*R*/get(); }
    String lambda() { Fn<Base> a = v -> v./*R*/get(); Fn<Base> b = (Base v) -> v./*R*/get(); return a.run(f) + b.run(f); }
    String pattern(Object o) { if (o instanceof Base v && v./*R*/get() != null) return v./*R*/get(); return v.get(); }
    String array(Base[] many, Base... more) { return many[0]./*R*/get() + more[0]./*R*/get(); }
    String each(java.util.List<Base> l) { String s = ""; for (Base v : l) s += v./*R*/get(); for (var v : l) s += v./*R*/get(); return s; }
}
"#,
    );
}

#[test]
fn method_references_and_chains() {
    check(
        r#"
//- /p/Use.java
package p;
interface Fn<A> { String run(A a); }
interface Get { String run(); }
class Base { String g$0et() { return ""; } Base next() { return this; } static Base of() { return new Base(); } }
class Other { String get() { return ""; } Other next() { return this; } Base base() { return null; } }
class Sub extends Base { Get s = super::/*R*/get; Get t = this::/*R*/get; }
class Use {
    Fn<Base> a = Base::/*R*/get; Fn<Other> b = Other::get; Fn<Sub> c = Sub::/*R*/get;
    String m(Base x, Other y) { Get g = x::/*R*/get; Get h = y::get; return x.next().next()./*R*/get() + y.next().get() + y.next().base()./*R*/get() + Base.of()./*R*/get() + p.Base.of()./*R*/get(); }
}
"#,
    );
}

#[test]
fn records_and_enum_constant_bodies() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { String g$0et() { return ""; } }
record Rec(Base base) { Rec { base./*R*/get(); } String m() { return base()./*R*/get() + base./*R*/get(); } }
enum Kind { A { String m() { return x./*R*/get() + own()./*R*/get(); } Base own() { return x; } }; Base x = new Base(); String m() { return ""; } }
"#,
    );
}

#[test]
fn statically_imported_methods() {
    check(
        r#"
//- /p/Util.java
package p;
public class Util { public static String g$0et() { return ""; } }
//- /p/One.java
package p;
import static p.Util./*R*/get;
class One { String m() { return /*R*/get(); } }
//- /p/All.java
package p;
import static p.Util.*;
class All { String m() { return /*R*/get(); } }
class Own { String get() { return ""; } String m() { return get(); } }
"#,
    );
}

#[test]
fn members_generated_by_lombok() {
    check(
        r#"
//- /lombok/Getter.java
package lombok;
public @interface Getter {}
//- /lombok/val.java
package lombok;
public @interface val {}
//- /p/Use.java
package p;
import lombok.Getter;
import lombok.val;
class Base { String g$0et() { return ""; } }
class Other { String get() { return ""; } }
@Getter class Holder { Base base; Other other; }
class Use { String m(Holder h) { val v = h.getBase(); return h.getBase()./*R*/get() + h.getOther().get() + v./*R*/get(); } }
"#,
    );
}

#[test]
fn receivers_whose_declared_type_does_not_resolve_and_broken_code() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { String g$0et() { return ""; } Base next() { return this; } }
class Partial extends Missing { Base base; }
class Use {
    Missing gone;
    String m(Partial p) { return gone.get() + p.base./*R*/get() + p.get(); }
    void broken(Base b) { b./*R*/get(; }
}
"#,
    );
}

#[test]
fn calls_with_the_wrong_number_of_arguments_stay_references() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { String g$0et(int added) { return ""; } }
class Other { String get(int a) { return ""; } }
class Use { String m(Base b, Other o) { return b./*R*/get() + b./*R*/get(1, 2) + o.get(1); } }
"#,
    );
}

#[test]
fn members_of_a_compact_source_file() {
    check(
        r#"
//- /Main.java
String g$0et() { return ""; }
void main() { /*R*/get(); }
class In { String m() { return /*R*/get(); } }
class Own { String get() { return ""; } String m() { return get(); } }
"#,
    );
}

#[test]
fn names_declared_elsewhere_in_the_member_do_not_hide_a_static_import() {
    check(
        r#"
//- /p/Consts.java
package p;
public class Consts { public static final Base SHARED = new Base(); }
class Base { String g$0et() { return ""; } Other[] list() { return null; } }
class Other { String get() { return ""; } Base[] list() { return null; } }
//- /p/Use.java
package p;
import static p.Consts.SHARED;
class Use {
    void field() { Object o = new Object() { Other SHARED; }; SHARED./*R*/get(); }
    void component() { record Rec(Other SHARED) {} SHARED./*R*/get(); }
    void before() { SHARED./*R*/get(); Other SHARED = new Other(); SHARED.get(); }
    void sibling() { { Other SHARED = new Other(); SHARED.get(); } SHARED./*R*/get(); }
}
//- /p/Loop.java
package p;
import static p.Items.*;
class Items { static Many many; }
class Many { Other[] get() { return null; } }
class Loop { void m() { for (Other SHARED : new Other[0]) SHARED.get(); for (Base b : new Base[0]) b./*R*/get(); } }
"#,
    );
}

#[test]
fn escaped_variable_names() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { String g$0et() { return ""; } }
class Other { String get() { return ""; } }
class Use { Other v; String m() { Base \u0076 = new Base(); return v./*R*/get(); } }
"#,
    );
}

#[test]
fn wildcards_multi_catch_resources_and_switch_patterns() {
    check(
        r#"
//- /p/Use.java
package p;
interface Named { String g$0et(); }
class Base implements Named, AutoCloseable { public String get() { return ""; } public void close() {} }
class Sub extends Base {}
class Other { String get() { return ""; } }
class Bad extends RuntimeException implements Named { public String get() { return ""; } }
class Worse extends RuntimeException implements Named { public String get() { return ""; } }
class Box<T extends Base> { T item; }
class Use {
    Other v;
    String wild(Box<? extends Sub> a, Box<?> b, Box<? super Sub> c) { return a.item./*R*/get() + b.item./*R*/get() + c.item./*R*/get(); }
    String caught() { try { return v.get(); } catch (Bad | Worse v) { return v./*R*/get(); } }
    String resource() { try (Base v = new Base()) { return v./*R*/get(); } }
    String loop() { for (Base v = new Base(); ; ) { return v./*R*/get(); } }
    String cases(Object o) { return switch (o) { case Base v -> v./*R*/get(); case Other v -> v.get(); default -> v.get(); }; }
}
"#,
    );
}

#[test]
fn unqualified_calls_to_methods_of_an_enclosing_class() {
    check(
        r#"
//- /p/Use.java
package p;
class Outer { String g$0et() { return ""; } class In { String m() { return /*R*/get(); } } }
class Far { String get() { return ""; } class In { String m() { return get(); } } }
"#,
    );
}

#[test]
fn methods_that_override_a_method_of_object() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { public String to$0String() { return ""; } }
class Other {}
class Use { String m(Base b, Object o, Other x) { return b./*R*/toString() + o./*R*/toString() + x./*R*/toString(); } }
"#,
    );
}

#[test]
fn types_named_inside_a_diamond_anonymous_class() {
    check(
        r#"
//- /p/Use.java
package p;
class Item { String get() { return ""; } }
class Holder<T> { static class Item { String g$0et() { return ""; } } }
class Use { Object m() { return new Holder<>() { String x() { return new Item()./*R*/get(); } }; } }
"#,
    );
}

#[test]
fn an_inaccessible_field_gives_way_to_a_member_type() {
    check(
        r#"
//- /p/Use.java
package p;
class C { private static Object X; static class X { static void h$0it() {} } }
class Use { void f() { C.X./*R*/hit(); } }
"#,
    );
}

#[test]
fn methods_that_are_not_inherited_do_not_hide_others_in_a_chain() {
    check(
        r#"
//- /p/Use.java
package p;
class R { void h$0it() {} }
class Parent { private Object make() { return null; } }
interface Factory { R make(); }
abstract class Use extends Parent implements Factory { void f() { make()./*R*/hit(); } }
class Outer { R make() { return null; } class In extends Parent { void f() { make()./*R*/hit(); } } }
"#,
    );
}

#[test]
fn results_of_generic_and_overloaded_methods_in_a_chain() {
    check(
        r#"
//- /p/Use.java
package p;
class R { void h$0it() {} }
abstract class Box<X, Y extends Number> {
    abstract <Z extends Number> Box<Y, Z> push(Z z);
    abstract Object pick(X x);
    abstract R pick(Y y);
    void f(Box<Object, Number> b, Integer i, Double d) { b.push(i).push(d).pick(d)./*R*/hit(); }
}
"#,
    );
}

#[test]
fn a_multi_catch_parameter_has_the_common_supertype() {
    check(
        r#"
//- /p/Use.java
package p;
class R { void h$0it() {} }
class E extends RuntimeException { R item; }
class A extends E { Object item; }
class B extends E {}
class Use { void f() { try { } catch (A | B e) { e.item./*R*/hit(); } } }
"#,
    );
}

#[test]
fn a_variable_is_looked_up_only_after_its_declaration() {
    check(
        r#"
//- /p/Use.java
package p;
class Factory { static Object h$0it(int x) { return null; } }
class Other { Object hit() { return null; } }
class Use {
    void f() { Object Factory = Factory./*R*/hit(); }
    void g() { for (Object Factory : (Object[]) Factory./*R*/hit(1)) { } }
    void h() { Other a = new Other(), b = (Other) a.hit(); }
    Factory late;
    void i(int[] all) { for (int one : all) Object late; late./*R*/hit(); }
}
"#,
    );
}

#[test]
fn type_parameters_and_packages_used_as_qualifiers() {
    check(
        r#"
//- /p/Use.java
package p;
class A { static void h$0it() {} }
class Holder { Object A; }
class Use<T extends A> {
    void f() { T./*R*/hit(); Object T = null; }
    void g() { p.A./*R*/hit(); Holder p = null; }
}
"#,
    );
}

#[test]
fn a_class_body_between_a_variable_and_its_use() {
    check(
        r#"
//- /p/Use.java
package p;
class R { void h$0it() {} }
class Has { R v; }
class Use { void f(Object v) { new Has() { void g() { v./*R*/hit(); } }; } }
"#,
    );
}

#[test]
fn a_package_with_the_name_of_a_class_in_the_unnamed_package() {
    check(
        r#"
//- /p.java
public class p { public static Object A; }
//- /p/A.java
package p;
public class A { public static void h$0it() {} }
//- /q/Use.java
package q;
class Use { void f() { p.A./*R*/hit(); } }
"#,
    );
}

#[test]
fn results_of_generic_methods_called_on_directly() {
    check(
        r#"
//- /p/Use.java
package p;
class R { void h$0it() {} }
class Box<T> { T item; void hit() {} }
class Use {
    <T> Box<T> box(T t) { return null; }
    <T> T same(T t) { return t; }
    void f(R r) { box(r).hit(); box(r).item./*R*/hit(); same(r)./*R*/hit(); }
}
"#,
    );
}

#[test]
fn a_supertype_named_through_an_inherited_member_type() {
    check(
        r#"
//- /p/Use.java
package p;
interface I { class B { public void h$0it() {} } }
class C extends C.B implements I {}
class Use { void f(C c) { c./*R*/hit(); } }
"#,
    );
}

#[test]
fn getclass_depends_on_the_receiver() {
    check(
        r#"
//- /java/lang/Object.java
package java.lang;
public class Object { public final native Class getClass(); }
//- /java/lang/Class.java
package java.lang;
public final class Class<T> { public native T newInstance(); }
//- /p/Use.java
package p;
class R { void h$0it() {} void f() { getClass().newInstance()./*R*/hit(); } }
"#,
    );
}

#[test]
fn old_style_arrays_and_varargs() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { String g$0et() { return ""; } }
class Use {
    Base field;
    String m(Base[] a, Base b[], Base... c) { Base d[] = b; return a[0]./*R*/get() + b[0]./*R*/get() + c[0]./*R*/get() + d[0]./*R*/get() + d.clone()[0]./*R*/get(); }
}
"#,
    );
}

/// 声明的类型和目标无关的调用，所在的方法体不推断。
#[test]
fn unrelated_receivers_do_not_infer_their_bodies() {
    let inferred = check(
        r#"
//- /p/Use.java
package p;
class Base { String g$0et() { return ""; } }
class Other { String get() { return ""; } Other next() { return this; } }
class Use {
    Other field;
    String a(Other o) { return o.get() + o.next().get(); }
    String b() { return field.get() + this.field.get(); }
    String c() { Other local = new Other(); return local.get() + new Other().get(); }
    String related(Base b) { return b./*R*/get(); }
}
"#,
    );
    assert_eq!(inferred, 1);
}

#[test]
fn receivers_found_through_casts_static_imports_and_raw_chains() {
    check(
        r#"
//- /p/Util.java
package p;
public class Util { public static final Base BASE = null; public static final Other OTHER = null; public static Base base() { return null; } public static Other other() { return null; } }
class Base { String g$0et() { return ""; } }
class Other { String get() { return ""; } }
class Box<T> { T item; T value() { return null; } Box<T> with(T t) { return this; } Base base() { return null; } Other other() { return null; } }
//- /p/Use.java
package p;
import static p.Util.*;
import static p.Util.BASE;
class Use {
    String casts(Object o) { return ((Base) o)./*R*/get() + ((Other) o).get(); }
    String imported() { return BASE./*R*/get() + OTHER.get() + base()./*R*/get() + other().get(); }
    String shadowed(Other BASE) { return BASE.get(); }
    String chains(Box<Base> a, Box<Other> b) { return a.with(null).with(null).value()./*R*/get() + b.with(null).value().get() + a.with(null).other().get() + b.with(null).base()./*R*/get(); }
    String diamond() { return new Box<>().with(null).base()./*R*/get() + new Box<>().other().get(); }
    String raw(Box b) { return b.with(null).base()./*R*/get() + b.with(null).other().get(); }
}
class Own { Other base() { return null; } String m() { return base().get(); } class In { String m() { return base().get() + other().get(); } } }
//- /p/Gone.java
package p;
import static gone.Missing.*;
import static p.Util.*;
class Gone { String m() { return ((Base) BASE)./*R*/get() + OTHER.get(); } }
"#,
    );
}

/// Casts, static imports and chains through generic classes are read from the declarations too.
#[test]
fn unrelated_chains_and_static_imports_do_not_infer_their_bodies() {
    let inferred = check(
        r#"
//- /p/Util.java
package p;
public class Util { public static final Other OTHER = null; public static Other other() { return null; } }
class Base { String g$0et() { return ""; } }
class Other { String get() { return ""; } }
class Box<T> { T value() { return null; } Box<T> with(T t) { return this; } Other other() { return null; } }
//- /p/Use.java
package p;
import static p.Util.*;
class Use {
    String a(Object o) { return ((Other) o).get(); }
    String b() { return OTHER.get() + other().get(); }
    String c(Box<Base> b) { return b.with(null).with(null).other().get(); }
    String d() { return new Box<>().with(null).other().get(); }
    String related(Base b) { return b./*R*/get(); }
}
"#,
    );
    assert_eq!(inferred, 1);
}

#[test]
fn type_arguments_that_are_inferred_do_not_choose_an_inherited_method() {
    for source in [
        r#"
//- /p/Use.java
package p;
class Base { int n; }
class Sub extends Base { int n; void h$0it() {} }
class Outer<A> { class Inner<T extends Base> { T item; Inner(T item) { this.item = item; } } }
class Use extends Outer<String> { int f() { new Outer<String>.Inner<>(new Sub()).item./*R*/hit(); return new Outer<String>.Inner<>(new Sub()).item.n; } }
"#,
        r#"
//- /p/Use.java
package p;
class Base { int n; }
class Sub extends Base { int n$0; void hit() {} }
class Outer<A> { class Inner<T extends Base> { T item; Inner(T item) { this.item = item; } } }
class Use extends Outer<String> { int f() { new Outer<String>.Inner<>(new Sub()).item.hit(); return new Outer<String>.Inner<>(new Sub()).item./*R*/n; } }
"#,
        r#"
//- /p/Use.java
package p;
class Base { int n; }
class Sub extends Base { int n; void h$0it() {} }
interface A { Base get(); }
interface B<T> { T get(); }
interface C<T extends Base> extends A, B<T> {}
class F { C<Sub> c; F(C<Sub> c) { this.c = c; } }
class Use { int f(C<Sub> c) { new F(c).c.get()./*R*/hit(); return new F(c).c.get().n; } }
"#,
        r#"
//- /p/Use.java
package p;
class Base { int n; }
class Sub extends Base { int n$0; void hit() {} }
interface A { Base get(); }
interface B<T> { T get(); }
interface C<T extends Base> extends A, B<T> {}
class F { C<Sub> c; F(C<Sub> c) { this.c = c; } }
class Use { int f(C<Sub> c) { new F(c).c.get().hit(); return new F(c).c.get()./*R*/n; } }
"#,
        r#"
//- /p/Use.java
package p;
import static p.Factory.make;
class Base { int n; }
class Sub extends Base { int n$0; void hit() {} }
interface A { Base get(); }
interface B<T> { T get(); }
interface C<T extends Base> extends A, B<T> {}
class Factory { public static C<Sub> make() { return null; } }
class Use { int f() { return make().get()./*R*/n; } }
"#,
        r#"
//- /p/Use.java
package p;
class A { int n; }
class B { int n; void h$0it() {} }
class Bag<T> {}
class Box<T> { A pick(T x) { return null; } B pick(String x) { return null; } }
abstract class Use { abstract Box<String> make(Bag<String> x); int f(Bag raw) { make(raw).pick("x")./*R*/hit(); return make(raw).pick("x").n; } }
"#,
        r#"
//- /p/Use.java
package p;
class A { int n; }
class B { int n$0; void hit() {} }
class Bag<T> {}
class Box<T> { A pick(T x) { return null; } B pick(String x) { return null; } }
abstract class Use { abstract Box<String> make(Bag<String> x); int f(Bag raw) { make(raw).pick("x").hit(); return make(raw).pick("x")./*R*/n; } }
"#,
        r#"
//- /p/Use.java
package p;
class Base { int n; }
class Sub extends Base { int n$0; void hit() {} }
interface A { Base get(); }
interface B<T> { T get(); }
interface C<T extends Base> extends A, B<T> {}
class Holder<T extends Base> { C<T> c; Holder(T t) {} }
class Use { Object f() { return new Holder<>(new Sub()) { int result = c.get()./*R*/n; }; } }
"#,
        r#"
//- /p/Use.java
package p;
class Base { int n; }
class Sub extends Base { int n; void h$0it() {} }
interface A { Base get(); }
interface B<T> { T get(); }
interface C<T extends Base> extends A, B<T> {}
class Holder<T extends Base> { C<T> c; Holder(T t) {} }
class Use { Object f() { return new Holder<>(new Sub()) { void r() { c.get()./*R*/hit(); } }; } }
"#,
        r#"
//- /p/Use.java
package p;
class Base { int n; }
class Sub extends Base { int n$0; }
interface A { Base get(); }
interface B<T> { T get(); }
interface C<T extends Base> extends A, B<T> {}
class Use { <T> C<T> make() { return null; } int f() { return this.<Sub>make().get()./*R*/n; } }
"#,
        r#"
//- /p/Use.java
package p;
class Base { }
class Sub extends Base { void h$0it() {} }
interface A { Base get(); }
interface B<T> { T get(); }
interface C<T extends Base> extends A, B<T> {}
class Use { <T> C<T> make() { return null; } void f() { this.<Sub>make().get()./*R*/hit(); } }
"#,
    ] {
        check(source);
    }
}

#[test]
fn a_generic_field_of_an_outer_class_that_the_inner_one_has_too() {
    for source in [
        r#"
//- /p/Use.java
package p;
class Left { int n; }
class Right { int n$0; }
class Box<T> { public T value; }
class Mask extends Box<Right> { private int value; }
class Use extends Box<Left> { void f() { class Local extends Mask { int read() { return value./*R*/n; } } } }
"#,
        r#"
//- /p/Use.java
package p;
class Left { int n$0; }
class Right { int n; }
class Box<T> { public T value; }
class Mask extends Box<Right> { private int value; }
class Use extends Box<Left> { void f() { class Local extends Mask { int read() { return value.n; } } } }
"#,
    ] {
        check(source);
    }
}

#[test]
fn a_method_of_a_generic_field_that_an_inner_class_inherits_with_another_type() {
    check(
        r#"
//- /p/Use.java
package p;
class Left { int n; }
class Right { int n; void h$0it() {} }
class Box<T> { public T value; }
class Mask extends Box<Right> { private int value; }
class Use extends Box<Left> { void f() { class Local extends Mask { void read() { value./*R*/hit(); } } } }
"#,
    );
}

#[test]
fn fields_hidden_by_variables_and_other_fields() {
    check(
        r#"
//- /p/Base.java
package p;
public class Base { protected int v$0al; static Base make() { return null; } }
class Sub extends Base {
    int all() { return /*R*/val + this./*R*/val + super./*R*/val + make()./*R*/val; }
    int param(int val) { return val + this./*R*/val; }
    int local() { int a = /*R*/val; int val = a; val++; return val; }
    int block() { { int val = 1; val++; } return /*R*/val; }
    int old(int val[]) { return val.length; }
    int arrays(Base a[], Base... b) { return a.val + b.val + a[0]./*R*/val; }
    int many(int... val) { return val.length; }
    int pattern(Object o) { return o instanceof Integer val ? val : /*R*/val; }
    int negated(Object o) { if (!(o instanceof Integer val)) return /*R*/val; return val; }
    int loop(int[] all) { for (int val : all) val++; for (int val = 0; val < 1; val++) { } return /*R*/val; }
    int caught() { try { return /*R*/val; } catch (RuntimeException val) { return val.hashCode(); } }
    Fn inferred = val -> val + this./*R*/val;
    Fn typed = (int val) -> val + super./*R*/val;
    Fn captured = x -> x + /*R*/val;
    Object own = new Object() { int val; int m() { return val; } };
    Object outer = new Object() { int m() { return /*R*/val; } int n(int val) { return val; } };
    int localClass() { class L { int val; int m() { return val; } } return new L().val + /*R*/val; }
}
interface Fn { int run(int x); }
class Hides extends Base { int val; int m() { return val + super./*R*/val + ((Base) this)./*R*/val; } }
class Outer { int val; class In extends Base { int m() { return /*R*/val + Outer.this.val; } } }
class Secret { private int val; } class Near { Base val; class In extends Secret { int m() { return val./*R*/val; } } }
class Has { Base val; int m() { return val./*R*/val + this.val./*R*/val; } }
record Rec(int val) { Rec { val++; } int twice() { return val * 2 + this.val; } }
record Canon(int val) { Canon(int val) { this.val = val; } }
//- /q/Far.java
package q;
class Far { int val; class In extends p.Base { int m() { return /*R*/val + Far.this.val; } } int m(p.Base b) { return val; } }
"#,
    );
}

#[test]
fn statically_imported_fields_and_enum_constants() {
    check(
        r#"
//- /p/Color.java
package p;
public enum Color { RE$0D, GREEN { Color other() { return /*R*/RED; } }; static final Color FIRST = /*R*/RED; Color other() { return this; } }
//- /p/Other.java
package p;
public class Other { public static final int RED = 1; }
//- /p/Use.java
package p;
import static p.Color./*R*/RED;
class Use {
    @interface Tag { Color value(); }
    @Tag(/*R*/RED) Object a = /*R*/RED;
    Object b = Color./*R*/RED, c = p.Color./*R*/RED, d = Other.RED;
    int m(Color c) { switch (c) { case /*R*/RED: return 1; default: return 0; } }
    Object n(Object RED) { return RED; }
    class In { int RED; int m() { return RED; } }
}
class Own { static final int RED = 1; int m(Color c) { switch (c) { case /*R*/RED: return RED; default: return 0; } } }
//- /p/Demand.java
package p;
import static p.Other.*;
class Demand { int m() { return RED; } }
//- /p/Gone.java
package p;
import static gone.Missing.*;
import static p.Color.*;
class Gone { Object m() { return Color./*R*/RED; } }
"#,
    );
}

#[test]
fn an_instance_field_is_not_imported() {
    check(
        r#"
//- /p/Use.java
package p;
import static p.Base./*R*/val;
class Base { int v$0al; }
class Use { int m() { return val; } }
"#,
    );
}

#[test]
fn class_names_hidden_by_variables_and_other_classes() {
    check(
        r#"
//- /p/Item.java
package p;
public class It$0em { public static int count; public static /*R*/Item make() { return new /*R*/Item(); } public static class Part {} }
//- /q/Item.java
package q;
public class Item { public static int count; }
//- /p/Use.java
package p;
class Use {
    /*R*/Item field = new /*R*/Item();
    int qualified() { return /*R*/Item.count + p./*R*/Item.count + q.Item.count; }
    Object part() { return new /*R*/Item.Part(); }
    Object array() { return new /*R*/Item[] { (/*R*/Item) null }; }
    Object body() { return new /*R*/Item() { int m() { return /*R*/Item.count; } }; }
    Fn ref = /*R*/Item::new;
    int variable(Use Item) { return Item.hashCode(); }
    Object local() { class Item { } return new Item(); }
    class In { class Item { static int count; } int m() { return Item.count + new Item().hashCode(); } }
    <Item> void parameter(Item it) { Item other = it; }
}
interface Fn { Object run(); }
//- /r/Use.java
package r;
import q.Item;
class Use { int m() { return new Item().hashCode() + Item.count; } }
"#,
    );
}

#[test]
fn constructors_are_still_told_apart_by_their_arguments() {
    check(
        r#"
//- /p/Use.java
package p;
class Item { I$0tem(int a) { } Item(String a) { /*R*/this(1); } }
class Use { Object a = new /*R*/Item(1), b = new Item(""); Object m() { return new /*R*/Item(2); } }
"#,
    );
}

#[test]
fn fields_in_broken_code() {
    check(
        r#"
//- /p/Use.java
package p;
public class Base { protected int v$0al; Base next; Base with(int a) { return this; } public static Base of(Base a) { return a; } public Base own() { return this; } }
class Call { int m(Base b) { return b.with(1)./*R*/val + b.with()./*R*/val; } }
class Partial extends Missing { int m(Base b) { return b./*R*/val + b.next./*R*/val; } }
class Twice { class In extends Base { { /*R*/val = 1; } int m() { return /*R*/val; } } class In extends Base { { val = 1; } int m() { return val; } } }
class Use extends Base {
    void a() { /*R*/val = ; }
    void b(Base b) { b./*R*/val. }
    void c() { if (/*R*/val }
    int d() { return /*R*/val; }
}
//- /p/Imported.java
package p;
import static p.Base.of;
import static p.Base.own;
class Imported { int m(Base b) { return of(b)./*R*/val + of(1)./*R*/val + own().val; } }
"#,
    );
}

/// The names of fields and classes do not depend on arguments, so their uses do not infer the bodies.
#[test]
fn uses_of_fields_and_classes_do_not_infer_their_bodies() {
    for (code, val, item) in [
        (
            "class Base { int v$0al; Base next; } class Item { static int val; }",
            "/*R*/",
            "",
        ),
        (
            "class Base { int val; Base next; } class It$0em { static int val; }",
            "",
            "/*R*/",
        ),
    ] {
        let inferred = check(&format!(
            r#"
//- /p/Base.java
package p;
{code}
//- /p/Use.java
package p;
class Use extends Base {{
    int a() {{ return {val}val + this.{val}val + {item}Item.val; }}
    int b(Base b) {{ return b.{val}val + b.next.next.{val}val; }}
    Object c() {{ return new {item}Item(); }}
    Object d() {{ {item}Item it = null; return it; }}
    int e(int val) {{ return val; }}
}}
"#
        ));
        assert_eq!(inferred, 0);
    }
}

#[test]
fn components_hidden_by_the_parameters_of_a_compact_constructor() {
    check(
        r#"
//- /p/Use.java
package p;
record Rec(int v$0al) {
    Rec { val++; }
    int twice() { return /*R*/val + this./*R*/val + /*R*/val(); }
}
"#,
    );
}

#[test]
fn methods_of_object_called_on_interfaces() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { public String to$0String() { return ""; } }
interface Named { }
class Use { String m(Named n) { return n./*R*/toString(); } }
"#,
    );
}

#[test]
fn the_type_arguments_of_a_diamond_are_inferred() {
    check(
        r#"
//- /p/Use.java
package p;
class Base { }
class Sub extends Base { void h$0it() {} }
class Box<T extends Base> { T item; Box(T item) { } }
class Use { void f() { new Box<>(new Sub()).item./*R*/hit(); } }
"#,
    );
}

#[test]
fn array_initializers_nested_deeper_than_the_array() {
    check(
        r#"
//- /p/Use.java
package p;
class Use {
    int v$0al;
    int[] flat = {/*R*/val, {val}};
    int[][] deep = {{/*R*/val}, {this./*R*/val}};
}
"#,
    );
    check(
        r#"
//- /p/Use.java
package p;
class It$0em { static int val; }
class Use {
    Object[] flat = {new /*R*/Item(), /*R*/Item.val, {new /*R*/Item(), Item.val}};
    Object[][] deep = {{new /*R*/Item(), /*R*/Item.val}};
}
"#,
    );
}

#[test]
fn classes_named_inside_a_qualified_anonymous_class() {
    for source in [
        r#"
//- /p/Use.java
package p;
class C { C() {} }
class Outer { class Inner { class C$0 { C() {} } } }
class Use { Object f(Outer o) { return o.new Inner() { Object g() { return new /*R*/C(); } }; } }
"#,
        r#"
//- /p/Use.java
package p;
class C { C() {} }
class Outer { class Inner { class C { C$0() {} } } }
class Use { Object f(Outer o) { return o.new Inner() { Object g() { return new /*R*/C(); } }; } }
"#,
        r#"
//- /p/Use.java
package p;
class C$0 { C() {} }
class Outer { class Inner { class C { C() {} } } }
class Use { Object f(Outer o) { return o.new Inner() { Object g() { return new C(); } }; } }
"#,
    ] {
        check(source);
    }
}

#[test]
fn places_that_inference_does_not_visit() {
    for source in [
        r#"
//- /p/Use.java
package p;
class Elem { int l$0ength; }
class Use { int a(Elem arr\u005b\u005d) { return arr.length; } int b(Elem \u002e\u002e\u002e xs) { return xs.length; } }
"#,
        r#"
//- /p/Use.java
package p;
class Use { static final int K$0 = 1; void f() { record Local() { @interface Flag { int value() default K; } } } }
"#,
        r#"
//- /p/Use.java
package p;
class A { static int n$0; int f() { return (A).n; } }
"#,
        r#"
//- /p/Use.java
package p;
class Result { int n$0; }
class Use { <T> Result make() { return null; } int f() { return this.<String>make.n; } }
"#,
        r#"
//- /p/Use.java
package p;
class C { C q$0; C() { q.this(); } Object f() { return q.new C[1]; } }
"#,
        r#"
//- /p/Use.java
package p;
interface Fn { void run(); }
class Use { int n$0; void take(Fn f, int i) {} void g() { take(x -> { n++; }); } }
"#,
    ] {
        check(source);
    }
}
