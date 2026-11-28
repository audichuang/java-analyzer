import java.util.AbstractList;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.function.Function;
import java.util.function.Supplier;

class Main {
    abstract static class Handler<T> {
        abstract void take(T value);
        public String label() { return "handler"; }
    }

    abstract static class Base<T> implements Comparator<T> {
        public int compare(T a, T b) { return 0; }
    }

    void diamond(List<String> names) {
        Comparator<String> bad1 = new /*@missing*/Comparator<>() {
            private int other(String a, String b) { return 0; }
        };
        Comparator<String> bad2 = new Comparator<>() {
            int /*@weaker*/compare(String a, String b) { return 0; }
        };
        Comparator<String> bad3 = new Comparator<>() {
            private int /*@private*/compare(String a, String b) { return 0; }
        };
        Comparator<String> bad4 = new /*@wrong_param*/Comparator<>() {
            private int compare(Integer a, Integer b) { return 0; }
        };
        Handler<String> bad5 = new /*@handler*/Handler<>() {
            private void take(Integer value) {}
        };
        Handler<String> bad6 = new Handler<>() {
            void take(String value) {}
            String /*@label*/label() { return "h"; }
        };
        Comparator<String> ok1 = new Comparator<>() {
            public int compare(String a, String b) { return 0; }
        };
        List<String> ok2 = new AbstractList<>() {
            public String get(int i) { return names.get(i); }
            public int size() { return names.size(); }
        };
        Handler<String> ok3 = new Handler<>() {
            void take(String value) {}
        };
        Base<String> ok4 = new Base<>() {};
        List<String> ok5 = new ArrayList<>(names);
        ok5.sort(new Comparator<>() {
            public int compare(String a, String b) { return a.length() - b.length(); }
        });
    }

    static class Box<E> {
        Comparator<E> ok7 = new Comparator<>() {
            public int compare(E a, E b) { return 0; }
        };
    }

    void targets(boolean flag) {
        Comparator<? super String> ok8 = new Comparator<>() {
            public int compare(String a, String b) { return 0; }
        };
        Supplier<Comparator<String>> ok9 = () -> new Comparator<>() {
            public int compare(String a, String b) { return 0; }
        };
        Comparator<String> ok10 = flag ? new Comparator<>() {
            public int compare(String a, String b) { return 0; }
        } : null;
        Comparator<String> ok11 = Collections.reverseOrder(new Comparator<>() {
            public int compare(String a, String b) { return 0; }
        });
        Object ok12 = new Comparator<>() {
            public int compare(Object a, Object b) { return 0; }
        };
        var ok13 = new Comparator<>() {
            public int compare(Object a, Object b) { return 0; }
        };
        Comparator<Object> ok14 = new Comparator<>() {
            public int compare(Object a, Object b) { return 0; }
        }.reversed();
    }

    static class Token {}

    abstract static class Src<T> {
        static class Token {}
        abstract Token get(T t);
    }

    abstract static class Many<T> extends Src<T> {
        abstract void put(List<Token> tokens);
    }

    // 类体里的 `Token` 是继承来的 `Src.Token`，不是外层的 `Main.Token`
    Src<String> ok15 = new Src<>() {
        Token get(String t) { return null; }
    };
    Many<String> ok16 = new Many<>() {
        Token get(String t) { return null; }
        void put(List<Token> tokens) {}
    };

    abstract static class Feed<T> {
        static class Token {}
        Function<Token, Token> handler;
        void take(Function<Token, Token> f) {}
        abstract T get();
    }

    // 外层匿名类继承来的 `Feed.Token` 也会遮住 `Main.Token`
    Feed<String> ok17 = new Feed<>() {
        String get() {
            handler = new Function<>() { public Token apply(Token t) { return t; } };
            take(new Function<>() { public Token apply(Token t) { return t; } });
            return "";
        }
    };
    Feed<String> ok18 = new Feed<String>() {
        String get() {
            handler = new Function<>() { public Token apply(Token t) { return t; } };
            return "";
        }
    };

    void local() {
        class Local extends Feed<String> {
            String get() {
                handler = new Function<>() { public Token apply(Token t) { return t; } };
                return "";
            }
        }
    }

    <T extends Comparable<T>> Comparator<T> ok6() {
        return new Comparator<>() {
            public int compare(T a, T b) { return a.compareTo(b); }
        };
    }
}
//? diag missing-implementation missing
//? diag invalid-override weaker
//? diag invalid-override private
//? diag missing-implementation wrong_param
//? diag missing-implementation handler
//? diag invalid-override label
//? diag exact
