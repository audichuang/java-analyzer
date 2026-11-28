//- /java/lang/invoke/MethodHandle.java lib:varhandle-stub scope:provided
package java.lang.invoke;

public abstract class MethodHandle {
    public void stubOnly() {}
}
//- /java/lang/invoke/VarHandle.java lib:varhandle-stub scope:provided
package java.lang.invoke;

// release 8 的平台里没有 VarHandle：只有 jar 里有，照样从 jar 里找到
public abstract class VarHandle {
    public Object stubGet() { return null; }
}
//- /app/Handles.java
package app;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.VarHandle;

class Handles {
    long call(MethodHandle mh) throws Throwable {
        MethodHandle same = mh.asType(mh.type());
        return (long) same.invokeExact();
    }

    Object get(VarHandle vh) {
        return vh.stubGet();
    }

    void stub(MethodHandle mh) {
        mh./*@stub*/stubOnly();
    }
}
//? level 8
//? diag unresolved-method stub
//? diag exact
