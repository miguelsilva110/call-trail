package com.acme.shop.order;

public interface OrderService {

    OrderDto create(CreateOrder req);

    OrderDto find(long id);

    void markPaid(long id);
}
