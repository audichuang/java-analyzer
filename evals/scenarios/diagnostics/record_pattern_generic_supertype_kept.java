class Main {
    interface A<T> {}
    record Box<T>(T value) implements A<T> {}
    record Pair<K, V>(K k, V v) implements A<K> {}

    int superBound(A<? super String> o) {
        if (o instanceof Box(var x)) return x./*@super*/length();
        return 0;
    }

    int raw(A o) {
        if (o instanceof Box(var x)) return x./*@raw*/length();
        return 0;
    }

    int notInferred(A<String> o) {
        if (o instanceof Pair(var k, var v)) return v./*@free*/length();
        return 0;
    }

    void mismatch(A<String> o) {
        if (o instanceof Box(var x)) {
            Integer i = /*@mismatch*/x;
        }
    }
}
//? diag unresolved-method super
//? diag unresolved-method raw
//? diag unresolved-method free
//? diag type-mismatch mismatch
//? diag exact
