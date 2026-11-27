import java.util.Collection;
import java.util.List;

class Main {
    abstract static class Num<T extends Number> {
        abstract void take(T value);
    }

    abstract static class Two<A, B extends A> {
        abstract void take(B value);
    }

    abstract static class Box<T> {
        Box(T seed) {}
        abstract void take(T value);
    }

    abstract static class Box2<T extends Number> {
        Box2(T seed) {}
        abstract void take(T value);
    }

    abstract static class Src<T> {
        Src(T seed) {}
        abstract T get();
    }

    abstract static class Src2<T> {
        Src2(Collection<T> seed) {}
        T get() { return null; }
    }

    static <T extends Number> void gen(Num<T> n) {}

    static void sink(Object o) {}

    void cases(List<String> names) {
        Num<Integer> bad1 = new /*@bad1*/Num<>() {
            void take(Number n) {}
        };
        Two<Number, Integer> bad2 = new /*@bad2*/Two<>() {
            void take(Number n) {}
        };
        Num<?> ok1 = new Num<>() {
            void take(Number n) {}
        };
        Num<? extends Integer> ok2 = new Num<>() {
            void take(Integer n) {}
        };
        Num<? super Integer> ok3 = new Num<>() {
            void take(Integer n) {}
        };
        Two<?, ?> ok4 = new Two<>() {
            void take(Object n) {}
        };
        Two<Number, ?> ok5 = new Two<>() {
            void take(Number n) {}
        };
        var ok6 = new Num<>() {
            void take(Number n) {}
        };
        sink(new Num<>() {
            void take(Number n) {}
        });
        gen(new Num<>() {
            void take(Number n) {}
        });
        Box<Integer> ok7 = new Box<>(5) {
            void take(Integer n) {}
        };
        Box<Number> ok8 = new Box<>(5) {
            void take(Number n) {}
        };
        var ok9 = new Box<>("s") {
            void take(String s) {}
        };
        Box2<?> ok10 = new Box2<>(5) {
            void take(Integer n) {}
        };
        Src<Number> ok11 = new Src<>(5) {
            Number get() { return 1.5; }
        };
        Src<Object> ok12 = new Src<>("x") {
            Object get() { return 1; }
        };
        Src2<CharSequence> ok13 = new Src2<CharSequence>(List.of()) {
            CharSequence get() { return ""; }
        };
        Src2<String> ok14 = new Src2<>(names) {
            String get() { return ""; }
        };
    }
}
//? diag missing-implementation bad1
//? diag missing-implementation bad2
//? diag exact
