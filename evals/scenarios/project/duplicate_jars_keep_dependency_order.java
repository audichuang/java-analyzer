//? module app lib:beta lib:alpha
//- /com/acme/Config.java lib:alpha
package com.acme;

public class Config {
    public static String alphaOnly() { return "alpha"; }
}
//- /com/acme/Config.java lib:beta
package com.acme;

public class Config {
    public static String betaOnly() { return "beta"; }
}
//- /app/src/main/java/demo/App.java module:app
package demo;

import com.acme.Config;

class App {
    // 两个普通 jar 里的同名类：和 javac 一样取类路径（依赖列表）上靠前的 beta
    String beta = Config.betaOnly();
    String alpha = Config./*@alpha*/alphaOnly();
}
//? diag unresolved-method alpha
//? diag exact
