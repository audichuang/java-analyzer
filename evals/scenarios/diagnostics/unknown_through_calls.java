// What an unresolved type passes through is unknown too; nothing is reported on it.
import java.util.*;
import java.util.function.*;
import /*@import*/missing.Thing;
class UnknownThroughCalls {
  static <A, R> R apply(A a, Function<A, R> f) { return f.apply(a); }
  static <I> I id(I i) { return i; }
  void m(Thing thing, String s) {
    id(id(thing)).foo();
    id(apply(s, x -> thing.convert(x))).foo();
    Optional.of(apply(s, x -> thing.convert(x))).map(z -> z.bar());
    Collections.max(thing.list(), Comparator.comparing(x -> x.size())).size();
    var sorted = thing.list().stream().sorted(Comparator.comparing(x -> x.id)).toList();
    id(id(s))./*@known*/foo();
  }
}
//? diag unresolved-import import
//? diag unresolved-method known
//? diag exact
