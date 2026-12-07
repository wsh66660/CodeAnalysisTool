package com.demo.modulea;

import com.demo.moduleb.ServiceB;

public class FacadeA {
    private final ServiceB serviceB;

    public FacadeA(ServiceB serviceB) {
        this.serviceB = serviceB;
    }

    public String process(String input) {
        return serviceB.handle(input);
    }
}
