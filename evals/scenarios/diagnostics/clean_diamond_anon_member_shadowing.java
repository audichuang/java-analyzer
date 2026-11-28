import java.util.List;

// 菱形匿名类自身声明或从父类型继承的成员类型必须遮蔽外层方法的同名局部类
class Main {
    static class /*@outer_k*/K<T> {}

    static class Box<T> extends Main {}

    static class PlainBox<T> {}

    static void m() {
        class K {}

        Box<String> inherited = new Box<>() {
            /*@f_k*/K<String> field;
            List</*@arg_k*/K<String>> list;
            {
                /*@i_k*/K<String> x = null;
                field = x;
            }
            private /*@m_k*/K<String> get() {
                return field;
            }
            class Nested {
                /*@n_k*/K<String> f;
            }
        };

        PlainBox<String> ownMember = new PlainBox<>() {
            class K<U> {}
            K<String> ownField;
            {
                K<String> x = null;
                ownField = x;
            }
            class NestedOwn {
                class K<U> {}
                K<String> f;
            }
            class NestedExt extends Main {
                /*@ne_k*/K<String> f;
            }
        };

        new K();
    }
}
//? def f_k -> outer_k
//? def arg_k -> outer_k
//? def i_k -> outer_k
//? def m_k -> outer_k
//? def n_k -> outer_k
//? def ne_k -> outer_k
//? diag none
