package com.acme.shop.order;

import com.acme.shop.events.EventPublisher;
import org.springframework.stereotype.Service;

@Service
public class OrderServiceImpl implements OrderService {

    private final OrderRepository repo;
    private final OrderMapper mapper;
    private final EventPublisher events;
    private final OrderValidator validator;

    public OrderServiceImpl(
            OrderRepository repo,
            OrderMapper mapper,
            EventPublisher events,
            OrderValidator validator) {
        this.repo = repo;
        this.mapper = mapper;
        this.events = events;
        this.validator = validator;
    }

    @Override
    public OrderDto create(CreateOrder req) {
        if (req.customer() == null) {
            throw new IllegalArgumentException("customer is required");
        }
        validator.validate(req);
        Order order = repo.save(mapper.toEntity(req));
        return mapper.toDto(order);
    }

    @Override
    public OrderDto find(long id) {
        Order order = repo.findById(id);
        return mapper.toDto(order);
    }

    @Override
    public void markPaid(long id) {
        Order order = repo.findById(id);
        validator.check(order);
    }
}
