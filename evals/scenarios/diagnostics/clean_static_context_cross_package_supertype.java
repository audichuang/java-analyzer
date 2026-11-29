//- /p/P.java
package p;

public class P {
    static class Base {}
}

//- /q/Base.java
package q;

public class Base {
    public int x;
}

//- /q/C.java
package q;

// `p.P.Base` 跨包不可继承，匿名类的父类型是同包的 `q.Base`，`x` 是继承来的字段
class C extends p.P {
    int x;

    static Object f() {
        return new Base() {
            int g() { return x; }
        };
    }
}
//? diag none
