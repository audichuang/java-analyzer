import java.util.*;

public class Sorter {
    Comparator<String> missing() {
        return new /*@d*/Comparator<>() {
            public int other(String a, String b) { return 0; }
        };
    }
    Comparator<String> weaker() {
        return new Comparator<>() {
            /*@w*/int compare(String a, String b) { return 0; }
        };
    }
}
//? diag missing-implementation d
//? diag invalid-override w
//? diag exact
