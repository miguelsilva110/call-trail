package com.acme.shop.order;

import java.util.List;

public record CreateOrder(String customer, List<String> items) {}
