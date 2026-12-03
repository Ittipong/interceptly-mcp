package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"os"
	"time"
)

func getenv(key, fallback string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return fallback
}

var inventoryURL = getenv("INVENTORY_URL", "http://localhost:8082")
var client = &http.Client{Timeout: 10 * time.Second}

type order struct {
	SKU string `json:"sku"`
	Qty int    `json:"qty"`
}

func call(method, url, requestID string, body any) (*http.Response, error) {
	var buf bytes.Buffer
	if body != nil {
		json.NewEncoder(&buf).Encode(body)
	}
	req, err := http.NewRequest(method, url, &buf)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-Request-ID", requestID)
	return client.Do(req)
}

func placeOrder(w http.ResponseWriter, r *http.Request) {
	var o order
	if err := json.NewDecoder(r.Body).Decode(&o); err != nil {
		http.Error(w, "bad order", http.StatusBadRequest)
		return
	}
	id := r.Header.Get("X-Request-ID")
	w.Header().Set("Content-Type", "application/json")

	stock, err := call("GET", fmt.Sprintf("%s/stock/%s", inventoryURL, o.SKU), id, nil)
	if err != nil {
		w.WriteHeader(http.StatusBadGateway)
		json.NewEncoder(w).Encode(map[string]string{"error": err.Error()})
		return
	}
	stock.Body.Close()

	reserved, err := call("POST", inventoryURL+"/reserve", id, o)
	if err != nil {
		w.WriteHeader(http.StatusBadGateway)
		json.NewEncoder(w).Encode(map[string]string{"error": err.Error()})
		return
	}
	defer reserved.Body.Close()
	// The bug to find: a failed reservation is reported as a pending order.
	status := "confirmed"
	if reserved.StatusCode != http.StatusOK {
		status = "pending"
	}
	json.NewEncoder(w).Encode(map[string]any{"orderId": fmt.Sprintf("ord-%d", time.Now().UnixMilli()%100000), "sku": o.SKU, "status": status})
}

func main() {
	port := getenv("PORT", "8081")
	http.HandleFunc("POST /orders", placeOrder)
	log.Printf("orders on :%s, inventory at %s", port, inventoryURL)
	log.Fatal(http.ListenAndServe(":"+port, nil))
}
