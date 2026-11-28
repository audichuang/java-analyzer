//- /java/lang/invoke/MethodHandle.java lib:varhandle-stub scope:provided
package java.lang.invoke;

// 编译期替身：像 netty-varhandle-stub 一样只有一个空壳，外加一个 JDK 没有的成员
public abstract class MethodHandle {
    public void stubOnly() {}
}
//- /app/Handles.java
package app;

import java.lang.invoke.MethodHandle;

class Handles {
    long call(MethodHandle mh) throws Throwable {
        MethodHandle same = mh.asType(mh.type());
        return (long) same.invokeExact();
    }

    long chained(MethodHandle mh) throws Throwable {
        return (long) mh.bindTo("x").asType(mh.type()).invokeExact();
    }

    void stub(MethodHandle mh) {
        // javac 用的是 JDK 的 MethodHandle，jar 里的同名类被忽略
        mh./*@stub*/stubOnly();
    }
}
//? diag unresolved-method stub
//? diag exact
