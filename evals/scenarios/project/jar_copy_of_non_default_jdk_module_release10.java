//- /javax/xml/bind/JAXBContext.java lib:jaxb-stub
package javax.xml.bind;

public abstract class JAXBContext {
    public static String stubOnly() { return ""; }
}
//- /javax/xml/bind/Contexts.java lib:jaxb-stub
package javax.xml.bind;

public final class Contexts {
    public static JAXBContext context() { return null; }
}
//- /java/lang/invoke/MethodHandle.java lib:varhandle-stub scope:provided
package java.lang.invoke;

public abstract class MethodHandle {
    public void stubOnly() {}
}
//- /app/Bind.java
package app;

import java.lang.invoke.MethodHandle;
import javax.xml.bind.Contexts;
import javax.xml.bind.JAXBContext;

class Bind {
    void run(MethodHandle mh) throws Exception {
        // release 10 默认不解析 java.se.ee 里的 java.xml.bind：javac 用类路径上的这一份
        JAXBContext.stubOnly();
        Contexts.context().stubOnly();
        JAXBContext./*@jdkOnly*/newInstance("app");
        // java.base 照样是平台模块，盖过 jar 里的替身
        mh./*@stub*/stubOnly();
    }
}
//? level 10
//? diag unresolved-method jdkOnly
//? diag unresolved-method stub
//? diag exact
