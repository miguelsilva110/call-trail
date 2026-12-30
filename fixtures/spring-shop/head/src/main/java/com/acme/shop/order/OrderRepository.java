package com.acme.shop.order;

public interface OrderRepository {

    Order save(Order order);

    Order findById(long id);
}
