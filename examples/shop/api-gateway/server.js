const http = require('node:http');
const crypto = require('node:crypto');

const port = Number(process.env.PORT || 3000);
const ordersUrl = process.env.ORDERS_URL || 'http://localhost:8081';
const shippingUrl = process.env.SHIPPING_API_URL || 'https://jsonplaceholder.typicode.com';

function cors(res) {
  res.setHeader('access-control-allow-origin', '*');
  res.setHeader('access-control-allow-headers', 'content-type, x-request-id');
  res.setHeader('access-control-allow-methods', 'GET, POST, OPTIONS');
}

function send(res, status, body) {
  res.writeHead(status, { 'content-type': 'application/json' });
  res.end(JSON.stringify(body));
}

http
  .createServer(async (req, res) => {
    cors(res);
    if (req.method === 'OPTIONS') return res.writeHead(204).end();
    if (req.method !== 'POST' || req.url !== '/api/checkout') return send(res, 404, { error: 'not found' });

    let raw = '';
    for await (const chunk of req) raw += chunk;
    const order = JSON.parse(raw || '{}');
    const requestId = req.headers['x-request-id'] || crypto.randomUUID();
    const headers = { 'content-type': 'application/json', 'x-request-id': requestId };
    res.setHeader('x-request-id', requestId);

    try {
      const quote = await fetch(`${shippingUrl}/users/1`, { headers: { 'x-request-id': requestId } });
      const shipping = quote.ok ? 'standard' : 'unknown';
      const placed = await fetch(`${ordersUrl}/orders`, {
        method: 'POST',
        headers,
        body: JSON.stringify({ sku: order.sku, qty: order.qty }),
      });
      const body = await placed.json();
      send(res, placed.status, { ...body, shipping, requestId });
    } catch (e) {
      console.error(`checkout ${requestId} failed:`, e.message);
      send(res, 502, { error: 'checkout failed', requestId });
    }
  })
  .listen(port, () => console.log(`api-gateway on http://localhost:${port}, orders at ${ordersUrl}`));
