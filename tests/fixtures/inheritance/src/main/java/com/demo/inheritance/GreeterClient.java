package com.demo.inheritance;

public class GreeterClient {
    private final Greeter greeter;

    public GreeterClient(Greeter greeter) {
        this.greeter = greeter;
    }

    public String hello(String name) {
        return greeter.greet(name);
    }
}
