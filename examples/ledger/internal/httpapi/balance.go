package httpapi

import (
	"encoding/json"
	"errors"
	"net/http"

	"example.com/ledger/internal/accounts"
)

func BalanceHandler(service *accounts.Service) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		id := r.PathValue("id")
		amount, err := service.Balance(r.Context(), id)
		if errors.Is(err, accounts.ErrNotFound) {
			http.NotFound(w, r)
			return
		}
		if err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}

		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]int64{"balance": amount})
	}
}
