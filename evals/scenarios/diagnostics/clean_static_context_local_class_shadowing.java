// 同一个方法体里声明在后面或兄弟块里的局部类不能遮蔽外层成员类（JLS §6.3）
class Main {
    int val;
    int pm() { return 0; }

    static class Base {
        int val;
        int pm() { return 1; }
    }

    static Object beforeLocalDecl() {
        Object o = new Base() {
            int f() { return val + pm(); }
        };
        class Base {}
        return o;
    }

    static Object afterSiblingBlock() {
        {
            class Base {}
            new Base();
        }
        return new Base() {
            int f() { return val + pm(); }
        };
    }

    static Object localExtendsBeforeDecl() {
        class Sub extends Base {
            int f() { return val + pm(); }
        }
        class Base {}
        return new Sub();
    }

    static Object localExtendsAfterSiblingBlock() {
        {
            class Base {}
            new Base();
        }
        class Sub extends Base {
            int f() { return val + pm(); }
        }
        return new Sub();
    }

    static int inScopeLocalStillResolves() {
        {
            class Base {
                int localOnly() { return 2; }
            }
            return new Base() {
                int f() { return localOnly(); }
            }.f();
        }
    }
}
//? diag none
