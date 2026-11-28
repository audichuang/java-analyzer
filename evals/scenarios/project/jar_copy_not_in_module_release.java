//? module ffm-stub level:8
//? module common level:8 ffm-stub@provided lib:varhandle-stub@provided
//? module jpms level:11 ffm-stub@provided lib:varhandle-stub@provided
//- /java/lang/invoke/MethodHandle.java lib:varhandle-stub scope:provided
package java.lang.invoke;

public abstract class MethodHandle {
    public void stubOnly() {}
}
//- /java/lang/invoke/VarHandle.java lib:varhandle-stub scope:provided
package java.lang.invoke;

public abstract class VarHandle {
    public Object stubGet() { return null; }
}
//- /ffm-stub/src/main/java/java/lang/Module.java module:ffm-stub
package java.lang;

// release 8 的平台里没有 java.lang.Module，像 netty-ffm-stub 一样作为替身模块提供
public final class Module {
    public boolean isNativeAccessEnabled() { return true; }
}
//- /common/src/main/java/app/Legacy.java module:common
package app;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.VarHandle;

class Legacy {
    // 整个工作区最高是 release 11（jpms），但 common 用 --release 8 编译：
    // release 8 平台里没有 Module 和 VarHandle，替身保留
    boolean nativeAccess(Module m) {
        return m.isNativeAccessEnabled();
    }

    Object get(VarHandle vh) {
        return vh.stubGet();
    }

    // MethodHandle 在 release 8 平台里已经存在，JDK 仍然盖过替身
    long call(MethodHandle mh) throws Throwable {
        return (long) mh.asType(mh.type()).invokeExact();
    }

    void stub(MethodHandle mh) {
        mh./*@commonStub*/stubOnly();
    }
}
//- /jpms/src/main/java/app/Modern.java module:jpms
package app;

import java.lang.invoke.VarHandle;

class Modern {
    // jpms 用 --release 11 编译：Module 和 VarHandle 都在平台里，JDK 盖过替身
    String name(Module m) {
        return m.getName();
    }

    boolean nativeAccess(Module m) {
        return m./*@jpmsModule*/isNativeAccessEnabled();
    }

    Object get(VarHandle vh) {
        return vh./*@jpmsVarHandle*/stubGet();
    }
}
//? diag unresolved-method commonStub
//? diag unresolved-method jpmsModule
//? diag unresolved-method jpmsVarHandle
//? diag exact
