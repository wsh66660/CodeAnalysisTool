package com.demo.spring;

import java.sql.Statement;
import javax.servlet.http.HttpServletRequest;

class UserDao {
    void handle(HttpServletRequest req) {
        String id = req.getParameter("id");
        execute(id);
    }

    void execute(String id) {
        try {
            Statement stmt = null;
            stmt.executeUpdate("select * from t where id = " + id);
        } catch (Exception e) {
        }
    }
}
