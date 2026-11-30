import java.util.*;

public class Sorter2 {
    Comparator<String> missing() {
        return new /*@d*/Comparator<String>() {
            public int other(String a, String b) { return 0; }
        };
    }
}
//? diag missing-implementation d
