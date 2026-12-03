# Example shop: four local services

A small shop to try Mobile Debug Proxy on local services. Nothing here is
special to the proxy: the services talk to each other through ordinary URL
settings, as most projects do.

```
browser ──> web (Node, :5173) ──> api-gateway (Node, :3000) ──> orders (Go, :8081) ──> inventory (Go, :8082)
                                        └──> https://jsonplaceholder.typicode.com (shipping quote)
```

- `api-gateway` reads `ORDERS_URL` and `SHIPPING_API_URL` and adds an
  `X-Request-ID` that every service passes on.
- `orders` reads `INVENTORY_URL`; its `Makefile` includes `.env`, which would
  normally override settings passed from outside.
- `inventory` answers 409 for SKU `B-2` (out of stock), and `orders` hides
  that from the gateway, which makes a good bug to find.

Needs Go 1.22+ and Node 20+. Start each service in its own terminal
(`npm run dev`, `make run`, `go run .`), or ask your AI assistant:

> Set up the backend in examples/shop with the debug proxy, start every service
> through it, open the shop in the browser, place an order for B-2 and tell me
> where it went wrong.
