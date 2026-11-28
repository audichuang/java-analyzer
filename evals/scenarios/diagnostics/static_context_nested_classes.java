import java.util.*;

public class Outer {
    int count;
    static int total;
    int get() { return count; }
    static int sget() { return total; }

    static {
        System.out.println(/*@b*/count);
        Object self = /*@h*/this;
        Runnable r = new Runnable() {
            public void run() { /*@a*/count++; }
        };
    }

    {
        count++;
    }

    static {
        int local = 1;
        total += local;
    }

    static Runnable anon() {
        return new Runnable() {
            public void run() { System.out.println(/*@f*/count + /*@m*/get()); }
        };
    }

    static int local() {
        class L {
            int both() { return /*@q*/Outer.this.count + /*@l*/count; }
        }
        return new L().both();
    }

    Object staticInAnon() {
        return new HashMap<String, Integer>() {
            static int first() { return /*@s*/size(); }
            static Object self() { return /*@t*/this; }
        };
    }

    private int secret;

    // 私有成员不被继承，匿名类里的 `secret` 是外层的实例字段
    static Object privateViaAnon() {
        return new Outer() {
            int peek() { return /*@p*/secret; }
        };
    }

    static Object ok1() {
        return new ArrayList<String>() {
            int ok() { return size() + modCount; }
        };
    }

    static Runnable ok2(int param) {
        int captured = param + 1;
        return new Runnable() {
            public void run() { System.out.println(param + captured + total + sget()); }
        };
    }

    Runnable ok3() {
        return new Runnable() {
            public void run() { System.out.println(count + get() + Outer.this.count); }
        };
    }

    static Object ok4() {
        return new Outer() {
            int ok() { return count + get(); }
        };
    }

    static int ok5() {
        class L {
            int count = 5;
            int own() { return count + twice(); }
            int twice() { return count * 2; }
            Object me() { return this; }
            int qualified() { return L.this.count; }
        }
        return new L().own();
    }

    interface Named {
        default String name() { return "n"; }
    }

    static Object ok6() {
        return new Named() {
            public String toString() { return name() + hashCode() + getClass(); }
        };
    }

    static Object ok7() {
        return new ArrayList<String>() {
            int ok() {
                class Deep {
                    int deep() { return size() + new Object() { int x() { return size(); } }.x(); }
                }
                return new Deep().deep();
            }
        };
    }

    static Object ok8() {
        List<String> list = new ArrayList<>() {
            public boolean isEmpty() { return size() == 0 && modCount == 0; }
        };
        return list;
    }

    static class Sized {
        int size() { return 0; }

        static Object ok9() {
            return new ArrayList<String>() {
                int ok() { return size(); }
            };
        }
    }

    enum Kind {
        A {
            int code() { return ordinal() + base(); }
        };
        int base() { return 1; }
        abstract int code();
    }
}
//? diag static-context f
//? diag static-context m
//? diag static-context q
//? diag static-context l
//? diag static-context s
//? diag static-context t
//? diag static-context b
//? diag static-context h
//? diag static-context a
//? diag static-context p
//? diag exact
