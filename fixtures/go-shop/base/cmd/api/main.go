package main

import (
	"net/http"

	"example.com/shop/internal/orders"
	"example.com/shop/internal/store"
)

func main() {
	svc := orders.NewService(store.NewPg())
	h := &handlers{svc: svc}
	mux := http.NewServeMux()
	mux.HandleFunc("GET /orders/{id}", h.get)
	mux.HandleFunc("POST /orders", h.create)
	_ = http.ListenAndServe(":8080", mux)
}

type handlers struct {
	svc *orders.Service
}

func (h *handlers) get(w http.ResponseWriter, r *http.Request) {
	h.svc.Find(r.PathValue("id"))
}

func (h *handlers) create(w http.ResponseWriter, r *http.Request) {
	h.svc.Create(r.PathValue("id"))
}
