import java.util.function.Consumer;

public class G<K> {
    <K1 extends K> G<K1> f(Consumer<? super K1> c) { return null; }

    static void t(Consumer<?> c, G<Object> g) {
        /*@call*/g.f(c);
    }
}
//? diag none
