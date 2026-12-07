package com.demo.nested;

public class Outer {
    private String name;

    public class Inner {
        public String describe() {
            return "inner of " + name;
        }
    }

    public static class StaticNested {
        public int value(int x) {
            return x * 2;
        }
    }

    public Inner createInner() {
        return new Inner();
    }
}
