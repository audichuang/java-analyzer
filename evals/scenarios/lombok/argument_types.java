//- /lombok/Data.java
package lombok;
public @interface Data {}
//- /lombok/With.java
package lombok;
public @interface With {}
//- /lombok/AllArgsConstructor.java
package lombok;
public @interface AllArgsConstructor {}
//- /lombok/RequiredArgsConstructor.java
package lombok;
public @interface RequiredArgsConstructor {}
//- /org/jetbrains/annotations/NotNull.java
package org.jetbrains.annotations;
public @interface NotNull {}
//- /app/User.java
package app;

import java.util.List;
import lombok.AllArgsConstructor;
import lombok.Data;
import lombok.With;

@Data
@AllArgsConstructor
public class User {
    @With private String name;
    private long age;
    private List<? extends Number> scores;
    private String[] tags;
}
//- /app/Box.java
package app;

import lombok.Data;

@Data
public class Box<T> { private T value; }
//- /app/NameBox.java
package app;
public class NameBox extends Box<String> {}
//- /app/Marked.java
package app;

import lombok.RequiredArgsConstructor;
import org.jetbrains.annotations.NotNull;

@RequiredArgsConstructor
public class Marked { @NotNull String text; int count; }
//- /app/Main.java
package app;

import java.util.ArrayList;
import java.util.List;

class Main {
    void wrong(User user, NameBox names) {
        user./*@setter*/setAge("1");
        user./*@with*/withName(1);
        names./*@inherited*/setValue(1);
        new /*@constructor*/User(1, "a", null, null);
    }

    void right(User user, NameBox names, Box<List<String>> lists, Integer boxed) {
        user.setAge(1);
        user.setAge(boxed);
        user.setScores(new ArrayList<>());
        user.setScores(List.of(1, 2.0));
        user.setTags(new String[] {"a"});
        user.withName(null).setAge('c');
        names.setValue("a");
        lists.setValue(new ArrayList<>());
        new User("a", 1, List.of(1), null);
        new Marked("x");
    }
}
//? diag argument-mismatch setter
//? diag argument-mismatch with
//? diag argument-mismatch inherited
//? diag argument-mismatch constructor
//? diag exact
