//- /p/A.java
package p;

public class A { public int x; }

//- /p/B.java
package p;

public class B { public static int x; }

//- /q/Main.java
package q;

import static p.A.*;
import static p.B.*;

// 按需静态导入只引入静态成员：`x` 是 `B.x`，`A.x` 是实例字段，不会被导入
class Main {
    static Runnable f() {
        return new Runnable() {
            public void run() { System.out.println(x); }
        };
    }

    static int g;

    static { g = x; }

    static int m() { return x; }
}
//? diag none
