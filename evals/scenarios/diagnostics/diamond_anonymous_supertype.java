// 菱形匿名类作实参时，父类型是 `new` 后面写的类，不是形参类型
abstract class Base<T> {
    abstract T make();
}

abstract class Child<T> extends Base<T> {
    T make() { return null; }
}

abstract class Bare<T> extends Base<T> {
}

class Main {
    static void sink(Base<String> b) {}

    void run() {
        sink(new /*@bad1*/Base<>() {});
        Base<String> b2 = new /*@bad2*/Bare<>() {};
        sink(new Child<>() {});
        sink(new Child<>() {
            String make() { return ""; }
        });
        Base<String> ok3 = new Child<>() {};
    }
}
//? diag missing-implementation bad1
//? diag missing-implementation bad2
//? diag exact
