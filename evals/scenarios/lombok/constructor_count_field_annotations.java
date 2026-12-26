//- /lombok/AccessLevel.java
package lombok;
public enum AccessLevel { PUBLIC, PROTECTED, PACKAGE, PRIVATE, NONE }
//- /lombok/Data.java
package lombok;
public @interface Data {}
//- /lombok/Singular.java
package lombok;
public @interface Singular {}
//- /lombok/RequiredArgsConstructor.java
package lombok;
public @interface RequiredArgsConstructor {}
//- /lombok/NonNull.java
package lombok;
public @interface NonNull {}
//- /lombok/Builder.java
package lombok;
public @interface Builder { @interface Default {} }
//- /lombok/experimental/FieldDefaults.java
package lombok.experimental;
public @interface FieldDefaults { lombok.AccessLevel level() default lombok.AccessLevel.NONE; boolean makeFinal() default false; }
//- /lombok/experimental/NonFinal.java
package lombok.experimental;
public @interface NonFinal {}
//- /app/Service.java
package app;

import lombok.AccessLevel;
import lombok.RequiredArgsConstructor;
import lombok.experimental.FieldDefaults;
import lombok.experimental.NonFinal;

@RequiredArgsConstructor
@FieldDefaults(level = AccessLevel.PRIVATE, makeFinal = true)
public class Service {
    String repository;
    String mailer;
    @NonFinal int calls;
}
//- /app/Form.java
package app;

import lombok.AccessLevel;
import lombok.Data;
import lombok.experimental.FieldDefaults;

@Data
@FieldDefaults(level = AccessLevel.PRIVATE)
public class Form {
    String name;
}
//- /app/Order.java
package app;

import java.util.List;
import lombok.Builder;
import lombok.RequiredArgsConstructor;
import lombok.Singular;

// The builder takes over the initial value, so the constructor sets `state` too
@Builder
@RequiredArgsConstructor
public class Order {
    @Builder.Default private final String state = "new";
    @Singular private final List<String> items;
}
//- /app/Draft.java
package app;

import lombok.Builder;
import lombok.NonNull;
import lombok.RequiredArgsConstructor;

@Builder
@RequiredArgsConstructor
public class Draft {
    @Builder.Default @NonNull private String title = "new";
}
//- /spec/lombok.config
lombok.accessors.capitalization = beanspec
//- /spec/Point.java
package spec;

import lombok.AccessLevel;
import lombok.Data;
import lombok.experimental.FieldDefaults;

@Data
@FieldDefaults(level = AccessLevel.PRIVATE)
public class Point {
    int xAxis;
}
//- /app/Main.java
package app;

import java.util.List;

class Main {
    void run(List<String> items) {
        new Service("repository", "mailer");
        new /*@service*/Service("repository");
        new Form().setName("name");
        new /*@form*/Form("name");
        new Order("new", items);
        new /*@order*/Order(items);
        new Draft("new");
        new /*@draft*/Draft();
        // The accessor name follows lombok.config
        new spec.Point().getxAxis();
        new spec./*@point*/Point(1);
    }
}
//? diag argument-mismatch service
//? diag argument-mismatch form
//? diag argument-mismatch order
//? diag argument-mismatch draft
//? diag argument-mismatch point
//? diag exact
