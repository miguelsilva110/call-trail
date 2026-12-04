package com.acme.shop.order;

public class OrderMapper {

    public Order toEntity(CreateOrder req) {
        return new Order();
    }

    public OrderDto toDto(Order order) {
        return new OrderDto(order.getId());
    }
}
