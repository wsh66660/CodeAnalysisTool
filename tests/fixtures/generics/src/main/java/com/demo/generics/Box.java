package com.demo.generics;

import java.util.List;
import java.util.Map;

public class Box<T> {
    private T value;

    public T get() {
        return value;
    }

    public void set(T value) {
        this.value = value;
    }

    public <U> Map<U, List<T>> pairWith(U key, List<Box<T>> others) {
        return java.util.Collections.singletonMap(key, others);
    }
}
