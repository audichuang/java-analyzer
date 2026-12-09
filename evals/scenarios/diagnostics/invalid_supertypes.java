interface Named {
}

interface Sized {
}

public class /*@publicName*/Other implements Named, Sized, /*@repeated*/Named {
}

interface Both extends Named, /*@repeatedExtends*/Named {
}

enum Kind implements Sized, /*@repeatedEnum*/Sized {
    A
}

class Custom extends /*@enumSuper*/Enum<Custom> {
    Custom() {
        super("custom", 0);
    }
}

class Point extends /*@recordSuper*/Record {
}

class Qualified extends /*@qualifiedRecord*/java.lang.Record {
}

interface Printable {
    default String /*@toString*/toString() {
        return "printable";
    }

    default int /*@hashCode*/hashCode() {
        return 1;
    }
}

class Holder {
    void local() {
        class Local extends /*@localEnum*/Enum<Local> {
            Local() {
                super("local", 0);
            }
        }
    }
}
//? diag public-type-file-name publicName
//? diag invalid-supertype repeated
//? diag invalid-supertype repeatedExtends
//? diag invalid-supertype repeatedEnum
//? diag invalid-supertype enumSuper
//? diag invalid-supertype recordSuper
//? diag invalid-supertype qualifiedRecord
//? diag invalid-override toString
//? diag invalid-override hashCode
//? diag invalid-supertype localEnum
//? diag exact
