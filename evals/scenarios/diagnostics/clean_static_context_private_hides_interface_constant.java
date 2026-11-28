//- /p/T.java
package p;

public class T { private int x; }

//- /p/I.java
package p;

public interface I { int x = 1; }

//- /p/Outer.java
package p;

// 父类的私有字段不被继承，`x` 是接口常量 `I.x`，不是外层类的实例字段
class Outer {
    int x;

    static int f() {
        class L extends T implements I {
            static int g() { return x; }
        }
        return L.g();
    }

    static class N extends T implements I {
        static int y;

        static { y = x; }
    }
}

//- /p/Nested.java
package p;

// 同样的结构，父类和接口是外层类的成员类型
class Nested {
    int x;

    static class T { private int x; }

    interface I { int x = 1; }

    static int f() {
        class L extends T implements I {
            static int g() { return x; }
        }
        return L.g();
    }
}
//? diag none
