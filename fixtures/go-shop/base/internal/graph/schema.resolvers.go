package graph

import "example.com/shop/internal/orders"

type Resolver struct {
	svc *orders.Service
}

type mutationResolver struct{ *Resolver }

func (r *mutationResolver) CreateOrder(id string) error {
	return r.svc.Create(id)
}
