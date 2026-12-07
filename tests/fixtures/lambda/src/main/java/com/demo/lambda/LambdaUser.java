package com.demo.lambda;

import java.util.List;
import java.util.function.Function;

public class LambdaUser {
    private final List<String> items;

    public LambdaUser(List<String> items) {
        this.items = items;
    }

    public String firstTransformed() {
        Function<String, String> upper = s -> s.toUpperCase();
        return items.stream()
                .map(upper)
                .findFirst()
                .orElse(null);
    }

    public void forEachItem(java.util.function.Consumer<String> action) {
        items.forEach(action);
    }
}
