package com.acme.shop.payments;

import com.acme.shop.order.OrderService;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;

@Component
public class PaymentListener {

    private final OrderService orderService;

    public PaymentListener(OrderService orderService) {
        this.orderService = orderService;
    }

    @KafkaListener(topics = "payments")
    public void onPayment(String id) {
        System.out.println("payment received " + id);
        orderService.markPaid(Long.parseLong(id));
    }
}
