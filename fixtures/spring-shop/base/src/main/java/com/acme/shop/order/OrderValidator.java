package com.acme.shop.order;

public class OrderValidator {

    public void validate(CreateOrder req) {
        if (req.items().isEmpty()) {
            throw new IllegalArgumentException("items are required");
        }
    }

    public void check(Order order) {
        if (order == null) {
            throw new IllegalStateException("order is missing");
        }
    }
}
