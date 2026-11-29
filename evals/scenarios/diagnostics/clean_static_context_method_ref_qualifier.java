import java.util.function.Supplier;

// 构造器方法引用 `X::new` 的限定名是类型，不是外层同名实例字段
class Main {
    int X;

    static class X {}

    static Object ctorRef() {
        return new Object() {
            Supplier<X> g() { return X::new; }
        };
    }
}
//? diag none
