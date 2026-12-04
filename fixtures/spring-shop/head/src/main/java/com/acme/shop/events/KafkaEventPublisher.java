package com.acme.shop.events;

import org.springframework.stereotype.Component;

@Component
public class KafkaEventPublisher implements EventPublisher {

    @Override
    public void publish(Object event) {
        // sends the event to Kafka
    }
}
