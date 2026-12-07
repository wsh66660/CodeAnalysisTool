package com.demo;

import java.util.List;

public class UserService {
    private String name;
    private int count;

    public UserService() {
        this.name = "default";
    }

    public String getName() {
        return name;
    }

    public int add(int a, int b) {
        int c = a + b;
        return c * 2;
    }

    public void loopTest(List<String> items) {
        for (String item : items) {
            if (item == null) {
                continue;
            }
            count = count + 1;
        }
    }
}

class Helper implements Runnable {
    @Override
    public void run() {
        System.out.println("helper");
    }
}
