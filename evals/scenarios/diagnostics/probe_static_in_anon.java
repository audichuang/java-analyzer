import java.util.*;

public class Holder {
    Object make() {
        return new HashMap<String, Integer>() {
            static int first() { return /*@s*/size(); }
        };
    }
}
//? diag static-context s
//? diag exact
