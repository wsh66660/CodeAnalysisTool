package com.demo.spring;

import org.springframework.web.bind.annotation.RestController;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;

@RestController
public class UserController {
    private final UserService userService;

    public UserController(UserService userService) {
        this.userService = userService;
    }

    @GetMapping("/users/{id}")
    public User getUser(@PathVariable Long id) {
        return userService.getUser(id);
    }
}

interface UserService {
    User getUser(Long id);
}

class UserServiceImpl implements UserService {
    @Override
    public User getUser(Long id) {
        return new User(id);
    }
}

class User {
    private final Long id;

    User(Long id) {
        this.id = id;
    }

    Long id() {
        return id;
    }
}
