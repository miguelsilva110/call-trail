package consumer

import (
	"github.com/confluentinc/confluent-kafka-go/v2/kafka"

	"example.com/shop/internal/orders"
)

type Consumer struct {
	c   *kafka.Consumer
	svc *orders.Service
}

func (k *Consumer) Run() {
	_ = k.c.SubscribeTopics([]string{"orders.created"}, nil)
	for {
		msg, err := k.c.ReadMessage(-1)
		if err != nil {
			continue
		}
		k.handle(msg)
	}
}

func (k *Consumer) handle(m *kafka.Message) {
	k.svc.Create(string(m.Value))
}
