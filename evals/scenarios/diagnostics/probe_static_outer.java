import java.util.*;

public class Outer {
    int count;
    int get() { return count; }

    static Runnable anon() {
        return new Runnable() {
            public void run() { System.out.println(/*@f*/count + /*@m*/get()); }
        };
    }

    static int local() {
        class L {
            int both() { return /*@q*/Outer.this.count; }
        }
        return new L().both();
    }

    static Object inherited() {
        return new ArrayList<String>() {
            int ok() { return size() + modCount; }
        };
    }
}
//? diag static-context f
//? diag static-context m
//? diag static-context q
//? diag exact
