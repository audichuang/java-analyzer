import java.util.function.Function;
import java.util.function.Predicate;
import java.util.function.Supplier;

// 同名方法同时存在实例重载和静态重载时，lambda / 方法引用实参会选中静态重载
class Main {
    void m(Runnable r) {}
    static void m(Supplier<String> s) {}

    void p(Predicate<String> pred) {}
    static void p(Function<String, String> fn) {}

    static String id(String s) { return s; }

    static Runnable inAnon() {
        return new Runnable() {
            public void run() {
                m(() -> "x");
                p((String s) -> s + "x");
                p(Main::id);
            }
        };
    }

    static void inStaticMethod() {
        m(() -> "x");
        p((String s) -> s + "x");
        p(Main::id);
    }

    static class Super {
        static void q(Function<String, String> fn) {}
    }

    static class Sub extends Super {
        void q(Predicate<String> pred) {}

        static Runnable inAnon() {
            return new Runnable() {
                public void run() {
                    q((String s) -> s + "x");
                    q(Main::id);
                }
            };
        }
    }
}
//? diag none
