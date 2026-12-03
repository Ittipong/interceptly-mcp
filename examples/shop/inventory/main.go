package main

import (
	"encoding/json"
	"log"
	"net/http"
	"os"
)

var stock = map[string]int{"A-1": 12, "B-2": 0}

func main() {
	port := os.Getenv("PORT")
	if port == "" {
		port = "8082"
	}
	http.HandleFunc("GET /stock/{sku}", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]any{"sku": r.PathValue("sku"), "available": stock[r.PathValue("sku")]})
	})
	http.HandleFunc("POST /reserve", func(w http.ResponseWriter, r *http.Request) {
		var o struct {
			SKU string `json:"sku"`
			Qty int    `json:"qty"`
		}
		json.NewDecoder(r.Body).Decode(&o)
		w.Header().Set("Content-Type", "application/json")
		if stock[o.SKU] < o.Qty {
			w.WriteHeader(http.StatusConflict)
			json.NewEncoder(w).Encode(map[string]string{"error": "out of stock", "sku": o.SKU})
			return
		}
		stock[o.SKU] -= o.Qty
		json.NewEncoder(w).Encode(map[string]any{"reserved": o.Qty, "sku": o.SKU})
	})
	log.Printf("inventory on :%s", port)
	log.Fatal(http.ListenAndServe(":"+port, nil))
}
