const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');

const port = process.env.PORT || 5173;
const page = fs.readFileSync(path.join(__dirname, 'index.html'));

http
  .createServer((req, res) => {
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    res.end(page);
  })
  .listen(port, () => console.log(`web on http://localhost:${port}`));
