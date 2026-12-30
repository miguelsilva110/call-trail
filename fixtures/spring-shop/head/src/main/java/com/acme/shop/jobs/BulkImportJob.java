package com.acme.shop.jobs;

import com.acme.shop.order.CreateOrder;
import com.acme.shop.order.OrderService;
import java.util.List;
import org.springframework.scheduling.annotation.Scheduled;
import org.springframework.stereotype.Component;

@Component
public class BulkImportJob {

    private final OrderService orderService;

    public BulkImportJob(OrderService orderService) {
        this.orderService = orderService;
    }

    @Scheduled(cron = "0 0 * * * *")
    public void run() {
        orderService.create(new CreateOrder("bulk", List.of()));
    }
}
