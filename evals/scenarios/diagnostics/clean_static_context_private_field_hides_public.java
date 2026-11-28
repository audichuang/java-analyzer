//- /p/P.java
package p;

public class P { public int x; }

//- /p/Q.java
package p;

public class Q extends P { private int x; }

//- /p/O.java
package p;

// `Q` 的私有字段隐藏了 `P.x`，自己又不被继承：子类里的 `x` 是外层类的静态字段
class O {
    static int x;

    static int f() {
        class L extends Q {
            static int g() { return x; }
        }
        return L.g();
    }

    static class N extends Q {
        static int y;

        static { y = x; }
    }
}

//- /p/Nested.java
package p;

// 同样的结构，父类是外层类的成员类型
class Nested {
    static int x;

    static class P { public int x; }

    static class Q extends P { private int x; }

    static int f() {
        class L extends Q {
            static int g() { return x; }
        }
        return L.g();
    }
}
//? diag none
