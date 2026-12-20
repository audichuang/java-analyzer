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

    static A<String> fromList(java.util.List<String> list) { return null; }

    int unchecked(java.util.List raw) {
        if (fromList(raw) instanceof Box(var x)) return x./*@unchecked*/length();
        return 0;
    }

    void mismatch(A<String> o) {
        if (o instanceof Box(var x)) {
            Integer i = /*@mismatch*/x;
        }
    }
    void listAssign(A<java.util.List<String>> o) {
        if (o instanceof Box(var x)) {
            java.util.List<Integer> y = /*@listassign*/x;
        }
    }

    java.util.List<Integer> listReturn(A<java.util.List<String>> o) {
        if (o instanceof Box(var x)) return /*@listreturn*/x;
        return null;
    }
}
//? diag unresolved-method super
//? diag unresolved-method raw
//? diag unresolved-method free
//? diag unresolved-method unchecked
//? diag type-mismatch mismatch
//? diag type-mismatch listassign
//? diag type-mismatch listreturn
//? diag exact
