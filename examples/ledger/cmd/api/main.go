package main

import (
	"log"
	"net/http"

	"example.com/ledger/internal/accounts"
	"example.com/ledger/internal/httpapi"
)

func main() {
	storage := accounts.Memory{"demo": {ID: "demo", Balance: 8900}}
	service := accounts.NewService(storage)
	http.HandleFunc("GET /accounts/{id}", httpapi.BalanceHandler(service))
	log.Fatal(http.ListenAndServe("127.0.0.1:8282", nil))
}
