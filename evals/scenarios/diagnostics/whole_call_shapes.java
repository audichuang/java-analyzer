// Shapes from real projects that depend on the parts of JLS 18 around the bounds: unchecked conversion,
// capture with bounds that name each other, unresolved overloads of a type variable's list, array supertypes.
import java.io.Serializable;
import java.util.*;
import java.util.concurrent.*;
import java.util.function.*;
class WholeCallShapes<Z> {
  // a diamond whose constructor needs an unchecked conversion makes the raw type
  static class Box<R> { R r; List<String> names; Box(List<R> l, R r) {} R get() { return r; } }
  static <Q> Q open(Box<Q> b) { return null; }
  void rawDiamond(List raw) {
    Box<String> any = new Box<>(raw, 1);
    String no = /*@erased*/new Box<>(raw, "").get();
    open(new Box<>(raw, ""))./*@object*/trim();
  }

  // the type parameters of the class bound each other
  static class Pair<A, S extends A> {}
  static <A, S extends A> S second(Pair<A, S> p) { return null; }
  void capture(Pair<?, ?> all, Pair<Number, ?> numbers) {
    second(all);
    Number n = second(numbers);
    Integer i = /*@capture*/second(numbers);
  }

  // List<Z> is not a List<CompletableFuture<?>>
  static class Wrapper<V> { Wrapper(V v) {} Wrapper(Throwable t) {} Wrapper(List<CompletableFuture<?>> l) {} }
  static <V> void take(V v) {}
  static <V> int take(List<String> v) { return 0; }
  void overloads(List<Z> own) {
    Wrapper<List<Z>> w = new Wrapper<>(own);
    Wrapper<Collection<Z>> up = new Wrapper<>(own);
    take(own);
    int no = /*@first*/take(own);
  }

  // arrays are Serializable and Cloneable (JLS 4.10.3)
  static <T extends Serializable> T[] array(T[] t) { return t; }
  static <T> T same(T a, Serializable b) { return a; }
  void arrays(String[] s) {
    Serializable a = same("", s);
    Cloneable c = same(s, array(s));
  }

  // the value of a lambda that returns a type variable in scope
  @SuppressWarnings("unchecked") static <T> T cast(Object o) { return (T) o; }
  static <M> M id(M m) { return m; }
  Function<Object, Z> create;
  void lambdaValue() {
    this.create = c -> cast(id(""));
    Supplier<Z> s = () -> { return cast(id("")); };
    Supplier<Z> no = () -> /*@value*/id("");
  }

  // the declared bounds of an anonymous diamond take part
  static class Frame {}
  interface Callback<A> { void onNext(A a); }
  static abstract class Template<S extends Callback<A>, A> implements Callback<A> {}
  static <T extends Callback<Frame>> T exec(T callback) { return callback; }
  void anonymous() {
    exec(new Template<>() { @Override public void onNext(Frame f) {} });
  }

  // a conditional without a target
  void conditional(boolean f, List<String> xs) {
    var a = f ? Optional.of(1) : Optional.empty();
    int no = /*@optional*/a;
    var b = f ? Collections.emptyList() : xs;
    int list = /*@list*/b;
    b.size();
    var c = f ? 1 : "";
    Comparable<?> both = c;
  }

  boolean literal(List<String> l) { return l.stream().anyMatch("x"::equalsIgnoreCase); }
}
//? diag type-mismatch erased
//? diag type-mismatch capture
//? diag type-mismatch first
//? diag type-mismatch value
//? diag type-mismatch optional
//? diag type-mismatch list
//? diag unresolved-method object
//? diag exact
