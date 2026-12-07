package com.demo.inheritance;

public interface Greeter {
    String greet(String name);
}

class FormalGreeter implements Greeter {
    @Override
    public String greet(String name) {
        return "Hello, " + name;
    }
}

class CasualGreeter implements Greeter {
    @Override
    public String greet(String name) {
        return "Hi, " + name;
    }
}
