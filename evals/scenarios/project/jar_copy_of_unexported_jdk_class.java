//- /jdk/internal/misc/Unsafe.java lib:internal-stub
package jdk.internal.misc;

public final class Unsafe {
    public static void stubOnly() {}
}
//- /app/Internal.java
package app;

import jdk.internal.misc.Unsafe;

class Internal {
    void run() {
        // java.base 不导出 jdk.internal.misc：javac 用类路径上的这一份
        Unsafe.stubOnly();
        Unsafe./*@jdkOnly*/getUnsafe();
    }
}
//? diag unresolved-method jdkOnly
//? diag exact
