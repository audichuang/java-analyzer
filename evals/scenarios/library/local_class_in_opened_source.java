//- /org/lib/Lib.java lib:core open
package org.lib;

// 打开的库源码里 class 文件的方法顺序（含合成默认构造器）和源码不同，局部类仍应正确解析
public class Lib {
    public static class K {}

    public void action() {
        class /*@local_k*/K<T> {}
        /*@use_k*/K<String> v = null;
        if (v != null) {
            v.toString();
        }
    }
}
//- /app/Main.java
package app;

import org.lib.Lib;

class Main {
    void run() {
        new Lib().action();
    }
}
//? def use_k -> local_k
//? diag none
