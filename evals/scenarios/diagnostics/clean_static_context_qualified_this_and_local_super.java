// 1. 限定式 this / super 的类型限定符不是实例字段（即使外层有同名实例字段）
// 2. 限定父类型（Base.Inner）和同类不同初始化块里声明的同名局部类不能引起误报
class Main {
    int L;
    int I;

    interface I {
        default int get() { return 1; }
    }

    static Object qualifiedThisShadowedByField() {
        class L {
            Object g() { return L.this; }
        }
        return new L().g();
    }

    static int qualifiedSuperShadowedByField() {
        return new I() {
            int g() { return I.super.get(); }
        }.g();
    }

    static class QualSuper {
        int x;

        static class Base {
            static class Inner {
                int x;
            }
        }

        static Object f() {
            Object o = new Base.Inner() {
                int g() { return x; }
            };
            class Base {
                static class Inner {}
            }
            return o;
        }
    }

    static class SplitStaticInit {
        int x;

        static class Base {
            int x;
        }

        static {
            new Base() {
                int g() { return x; }
            };
        }

        static {
            class Base {}
            new Base();
        }
    }

    static class FieldAndInit {
        int x;

        static class Base {
            int x;
        }

        static Object o = new Base() {
            int g() { return x; }
        };

        {
            class Base {}
            new Base();
        }
    }
}
//? diag none
