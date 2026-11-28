//- /java/lang/invoke/MethodHandle.java lib:android boot
package java.lang.invoke;

// 启动类路径（像 android.jar）上的平台类：宿主 JDK 的同名类不能盖过它
public abstract class MethodHandle {
    public void bootOnly() {}
}
//- /app/Handles.java
package app;

import java.lang.invoke.MethodHandle;

class Handles {
    void run(MethodHandle mh) {
        mh.bootOnly();
        mh./*@jdkOnly*/asType(null);
    }
}
//? diag unresolved-method jdkOnly
//? diag exact
