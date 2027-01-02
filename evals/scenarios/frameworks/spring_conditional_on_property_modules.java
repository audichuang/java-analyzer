//? module app core lib:boot
//? module core lib:boot
//? module other lib:boot
//- /app/src/main/java/app/Secured.java module:app
package app;

import org.springframework.boot.autoconfigure.condition.ConditionalOnProperty;

@ConditionalOnProperty(name = "/*@app*/security.enable", havingValue = "true")
class Secured {}

//- /app/src/main/java/app/AppProperties.java module:app
package app;

import org.springframework.boot.autoconfigure.condition.ConditionalOnProperty;
import org.springframework.boot.context.properties.ConfigurationProperties;

@ConfigurationProperties("app")
@ConditionalOnProperty(prefix = "app", name = "/*@enableduse*/enabled")
class AppProperties {
    private int port;
}

//- /other/src/main/java/other/Open.java module:other
package other;

import org.springframework.boot.autoconfigure.condition.ConditionalOnProperty;

@ConditionalOnProperty(name = "/*@other*/security.enable", havingValue = "false")
class Open {
    @ConditionalOnProperty("app.url")
    static class Linked {}
}

//- /org/springframework/boot/autoconfigure/condition/ConditionalOnProperty.java lib:boot
package org.springframework.boot.autoconfigure.condition;

public @interface ConditionalOnProperty {
    String[] value() default {};
    String prefix() default "";
    String[] name() default {};
    String havingValue() default "";
}

//- /org/springframework/boot/context/properties/ConfigurationProperties.java lib:boot
package org.springframework.boot.context.properties;

public @interface ConfigurationProperties {
    String value() default "";
}

//- /app/src/main/resources/application.properties module:app
/*@enabled*/app.enabled=true
/*@typo*/app.potr=3
/*@unrelated*/app.url=https://example.org

//- /core/src/main/resources/application.properties module:core
/*@coredef*/security.enable=true

//- /other/src/main/resources/application.properties module:other
/*@otherdef*/security.enable=false

//? def app -> coredef
//? def other -> otherdef
//? refs coredef = app
//? refs otherdef = other
//? refs enabled = enableduse
//? diag unknown-config-property typo
//? diag unknown-config-property unrelated
//? diag only unknown-config-property
