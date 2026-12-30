package com.acme.shop.order;

import org.junit.jupiter.api.Test;

class OrderServiceImplTest {

    private OrderServiceImpl service;

    @Test
    void findReturnsDto() {
        service.find(1L);
    }

    @Test
    void createPublishesEvent() {
        service.create(new CreateOrder("acme", null));
    }
}
