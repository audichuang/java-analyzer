interface Main {
    /*@staticInit*/static {
    }
}

@interface Tag {
    /*@instanceInit*/{
    }
}

class Holder<T> {
    int number = /*@primitive*/{1};
    Object object = /*@object*/{};
    T value = /*@typeVariable*/{};

    void local() {
        /*@localAnnotation*/@interface Local {
        }
        class Inner {
            /*@inLocalClass*/@interface Nested {
            }
        }
        String text = /*@localInit*/{"a"};
    }
}
//? diag not-allowed-here staticInit
//? diag not-allowed-here instanceInit
//? diag invalid-array-creation primitive
//? diag invalid-array-creation object
//? diag invalid-array-creation typeVariable
//? diag not-allowed-here localAnnotation
//? diag not-allowed-here inLocalClass
//? diag invalid-array-creation localInit
//? diag exact
