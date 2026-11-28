//- /org/springframework/web/bind/annotation/RequestMapping.java
package org.springframework.web.bind.annotation;
public @interface RequestMapping { String[] value() default {}; String[] path() default {}; }
//- /org/springframework/web/bind/annotation/GetMapping.java
package org.springframework.web.bind.annotation;
public @interface GetMapping { String[] value() default {}; String[] path() default {}; }
//- /org/springframework/web/bind/annotation/PostMapping.java
package org.springframework.web.bind.annotation;
public @interface PostMapping { String[] value() default {}; String[] path() default {}; }
//- /org/springframework/web/bind/annotation/RestController.java
package org.springframework.web.bind.annotation;
public @interface RestController {}
//- /org/springframework/cloud/openfeign/FeignClient.java
package org.springframework.cloud.openfeign;
public @interface FeignClient { String value() default ""; String name() default ""; String url() default ""; String path() default ""; }
//- /app/ApiConstants.java
package app;

public interface ApiConstants {
    String PREFIX = "/rpc-api/user";
    String GET = "/get";
    String BASE = PREFIX + "/v1";
}
//- /app/UserController.java
package app;

import org.springframework.web.bind.annotation.*;

@RestController
@RequestMapping(ApiConstants.PREFIX)
public class UserController {
    @GetMapping("/get")
    public String /*@get*/get() { return ""; }

    @GetMapping(ApiConstants.GET + "/by-id")
    public String /*@byId*/byId() { return ""; }

    @GetMapping("/a" + "/b")
    public String /*@concat*/concat() { return ""; }

    @PostMapping(value = ApiConstants.GET)
    public String /*@post*/post() { return ""; }

    @GetMapping("/literal")
    public String /*@literal*/literal() { return ""; }
}
//- /app/VersionedController.java
package app;

import static app.ApiConstants.BASE;

import org.springframework.web.bind.annotation.*;

@RestController
@RequestMapping(path = {BASE})
public class VersionedController {
    @GetMapping("/ping")
    public String /*@ping*/ping() { return ""; }
}
//- /app/UserApi.java
package app;

import org.springframework.cloud.openfeign.FeignClient;
import org.springframework.web.bind.annotation.GetMapping;

@FeignClient(name = "demo", path = ApiConstants.PREFIX)
public interface UserApi {
    @GetMapping(ApiConstants.GET + "/by-id")
    String /*@cliById*/byId();
}
//- /app/LiteralApi.java
package app;

import org.springframework.cloud.openfeign.FeignClient;
import org.springframework.web.bind.annotation.GetMapping;

@FeignClient("demo")
public interface LiteralApi {
    @GetMapping(ApiConstants.PREFIX + "/literal")
    String /*@cliLiteral*/literal();
}
//? symbol "/rpc-api" "GET /rpc-api/user/get" get
//? symbol "/rpc-api" "GET /rpc-api/user/get/by-id" byId
//? symbol "/rpc-api" "GET /rpc-api/user/a/b" concat
//? symbol "/rpc-api" "POST /rpc-api/user/get" post
//? symbol "/rpc-api" "GET /rpc-api/user/v1/ping" ping
//? def cliById -> byId
//? impl cliLiteral -> literal
//? refs byId = cliById
//? refs literal = cliLiteral
//? diag none
