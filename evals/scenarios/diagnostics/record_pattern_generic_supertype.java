import java.util.List;
import java.util.function.Supplier;

class Main {
    interface A<T> {}
    interface B<U> extends A<U> {}
    sealed interface S<T> permits Box {}
    interface I<X, Y> {}

    record Box<T>(T value) implements A<T>, S<T> {}
    record Deep<T>(T value) implements B<T> {}
    record Swap<P, Q>(P p, Q q) implements I<Q, P> {}
    record Items<T>(List<T> items) implements A<T> {}

    static int use(String s) { return 1; }
    static int use(Object o) throws Exception { return 2; }

    int basic(A<String> o) {
        if (o instanceof Box(var /*@x*/x)) return x.length() + use(x);
        return 0;
    }

    int viaSwitch(S<String> o) {
        return switch (o) { case Box(var /*@sw*/v) -> v.length(); };
    }

    int multiLevel(A<String> o) {
        if (o instanceof Deep(var /*@deep*/d)) return d.length();
        return 0;
    }

    int swapped(I<String, Integer> o) {
        if (o instanceof Swap(var /*@p*/p, var /*@q*/q)) return p.intValue() + q.length();
        return 0;
    }

    int nested(A<Box<String>> o) {
        if (o instanceof Box(Box(var /*@inner*/s))) return s.length();
        return 0;
    }

    List<String> generic(A<String> o) {
        if (o instanceof Box(var x)) return List.of(x);
        if (o instanceof Items(var /*@items*/items)) return items;
        return null;
    }

    int captured(A<String> o) {
        if (o instanceof Box(var x)) {
            Supplier<Integer> s = () -> x.length();
            return s.get();
        }
        return 0;
    }
    record Wrap<T>(Box<String> inner, T tag) {}

    record R<T>(Object v) implements A<T> {}

    record Data(List<String> data) {}

    List<String> componentsFromEndedLocal(Object o) {
        { record Data(List<Integer> data) {} }
        if (o instanceof Data(var x)) return x;
        return null;
    }

    Object shadowedByEndedLocal(A<String> o) {
        { record R<T>(T v) implements A<T> {} }
        if (o instanceof R(var x)) return (Integer) x;
        return null;
    }

    void wildcardSelector(Box<? extends Number> b) {
        if (b instanceof Box(var v)) {
            Number n = v;
            System.out.println(n);
        }
    }

    void rawOuter(Object o) {
        if (o instanceof Wrap(Box(var s), var tag)) {
            Object y = s;
            System.out.println(y + "" + tag);
        }
    }
}
//? diag none
//? hover x ~ "String x"
//? hover sw ~ "String v"
//? hover deep ~ "String d"
//? hover p ~ "Integer p"
//? hover q ~ "String q"
//? hover inner ~ "String s"
//? hover items ~ "List<String> items"
