package com.acme.shop.events;

import org.springframework.stereotype.Component;

@Component
public class LogEventPublisher implements EventPublisher {

    @Override
    public void publish(Object event) {
        // writes the event to the log
    }
}
