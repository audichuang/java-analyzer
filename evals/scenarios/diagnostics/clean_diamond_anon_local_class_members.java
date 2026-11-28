// 菱形匿名类的字段、初始化块和方法都应该看得到外层方法里声明的局部类
class Main {
    static class K {}

    static class Box<T> {}

    static void m() {
        class /*@local_k*/K<T> {}

        Box<String> diamond = new Box<>() {
            /*@field_k*/K<String> field;
            {
                /*@init_k*/K<String> x = null;
                field = x;
            }
            private /*@method_k*/K<String> get() {
                return field;
            }
        };

        Box<String> explicit = new Box<String>() {
            /*@exp_field_k*/K<String> field;
            {
                /*@exp_init_k*/K<String> x = null;
                field = x;
            }
        };

        class Local {
            /*@loc_field_k*/K<String> field;
            {
                /*@loc_init_k*/K<String> x = null;
                field = x;
            }
        }

        new Local();
    }
}
//? def field_k -> local_k
//? def init_k -> local_k
//? def method_k -> local_k
//? def exp_field_k -> local_k
//? def exp_init_k -> local_k
//? def loc_field_k -> local_k
//? def loc_init_k -> local_k
//? diag none
