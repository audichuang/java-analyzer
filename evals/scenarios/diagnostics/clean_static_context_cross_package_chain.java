//- /p/A.java
package p;

public class A { int x; int get() { return x; } }

//- /q/B.java
package q;

public class B extends p.A {}

//- /p/O.java
package p;

// `A` 的包私有成员经别的包里的 `q.B` 不被继承：简单名指向外层类的静态成员
class O {
    static int x;

    static int get() { return 0; }

    static int f() {
        class L extends q.B {
            static int g() { return x + get(); }
        }
        return L.g();
    }

    static class N extends q.B {
        static int y;

        static { y = x + get(); }
    }
}
//? diag none
