/* Minimal static server for the committed browser tests. It serves the real
   `website/` files and answers the few read-only API routes the shell calls. */
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(fileURLToPath(new URL('../../website/', import.meta.url)));
const PORT = Number(process.argv[2] || process.env.MORROW_BROWSER_PORT || 4173);

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.wasm': 'application/wasm',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.ico': 'image/x-icon',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
  '.txt': 'text/plain; charset=utf-8',
};

function sendJson(response, status, body) {
  response.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Cache-Control': 'no-store',
    'Access-Control-Allow-Origin': '*',
  });
  response.end(JSON.stringify(body));
}

const server = http.createServer((request, response) => {
  const url = new URL(request.url, 'http://127.0.0.1');
  const pathname = decodeURIComponent(url.pathname);

  if (pathname === '/api/v1/health') {
    sendJson(response, 200, { api: 'morrow-registry-v1', package_format: '1.0', status: 'ok' });
    return;
  }
  if (pathname === '/api/v1/packages') {
    sendJson(response, 200, { packages: [], total: 0 });
    return;
  }
  if (pathname.startsWith('/api/v1/')) {
    sendJson(response, 404, { error: { code: 'not_found', message: 'Not found in the browser test server' } });
    return;
  }

  const relative = pathname === '/' ? 'index.html' : pathname.replace(/^\/+/, '');
  let filePath = path.resolve(ROOT, relative);
  if (filePath !== ROOT && !filePath.startsWith(ROOT + path.sep)) {
    response.writeHead(403);
    response.end('Forbidden');
    return;
  }
  if (!fs.existsSync(filePath) || fs.statSync(filePath).isDirectory()) {
    if (!path.extname(relative)) {
      filePath = path.join(ROOT, 'index.html');
    } else {
      response.writeHead(404);
      response.end('Not found');
      return;
    }
  }
  fs.readFile(filePath, (error, data) => {
    if (error) {
      response.writeHead(404);
      response.end('Not found');
      return;
    }
    response.writeHead(200, {
      'Content-Type': MIME[path.extname(filePath).toLowerCase()] || 'application/octet-stream',
      'Cache-Control': 'no-store',
    });
    response.end(data);
  });
});

server.listen(PORT, '127.0.0.1', () => {
  process.stdout.write(`Morrow browser test server: http://127.0.0.1:${PORT}/\n`);
});
