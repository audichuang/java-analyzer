//- /p/Base.java
package p;

public class Base { int x; int get() { return x; } }

//- /q/Main.java
package q;

// 父类的私有成员、别的包里父类的包私有成员不被继承：简单名指向外层类的静态成员
class Main {
    static int x;

    static int get() { return x; }

    static class Base {
        private int x;

        private int get() { return x; }
    }

    static class D extends Base {
        static int y;

        static { y = x + get(); }
    }

    static int f() {
        class L extends Base {
            static int g() { return x + get(); }
        }
        return L.g();
    }

    static Object a() {
        return new Base() {
            static int g() { return x + get(); }
        };
    }

    static class E extends p.Base {
        static int y;

        static { y = x + get(); }
    }

    // 同一个静态方法里两个同名局部类，`K.this` 各指各的
    static int d() {
        if (q.Main.class != null) {
            class K { int w; int g() { return K.this.w; } }
            return new K().g();
        } else {
            class K { int w; int g() { return K.this.w; } }
            return new K().g();
        }
    }
}
//? diag none
