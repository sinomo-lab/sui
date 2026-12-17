// A static server for a prepared web demo `dist`, with the response headers
// of a real static host: the Brotli or gzip sidecars that `prepare-dist.mjs`
// wrote, and cache lifetimes. `trunk serve` sends neither, so load numbers
// taken from it say little about a deployed build.
import { createReadStream } from 'node:fs';
import { stat } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname, join, normalize, resolve, sep } from 'node:path';

const MIME = {
  '.css': 'text/css; charset=utf-8',
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.otf': 'font/otf',
  '.svg': 'image/svg+xml',
  '.ttf': 'font/ttf',
  '.wasm': 'application/wasm',
};

async function fileSize(path) {
  try {
    const info = await stat(path);
    return info.isFile() ? info.size : null;
  } catch {
    return null;
  }
}

/**
 * Serves `dist` on 127.0.0.1.
 *
 * `encoding` is the best encoding the host negotiates: `br` for a host that
 * serves the Brotli sidecars, `gzip` for one that only gzips (GitHub Pages),
 * `none` for one that sends the files as they are.
 *
 * Returns `{ url, close, requests }`; `requests` collects one record per
 * response with the bytes that went over the wire.
 */
export async function startServer(dist, { encoding = 'br', port = 0 } = {}) {
  const root = resolve(dist);
  const requests = [];
  const server = createServer(async (request, response) => {
    const url = new URL(request.url, 'http://127.0.0.1');
    let relative = decodeURIComponent(url.pathname);
    if (relative.endsWith('/')) relative += 'index.html';
    const path = normalize(join(root, relative));
    if (path !== root && !path.startsWith(root + sep)) {
      response.writeHead(403).end();
      return;
    }
    const size = await fileSize(path);
    if (size === null) {
      response.writeHead(404).end();
      return;
    }

    const accepted = String(request.headers['accept-encoding'] ?? '');
    let body = path;
    let bodySize = size;
    let contentEncoding = null;
    const candidates =
      encoding === 'br' ? [['br', '.br'], ['gzip', '.gz']] : encoding === 'gzip' ? [['gzip', '.gz']] : [];
    for (const [name, suffix] of candidates) {
      if (!accepted.includes(name)) continue;
      const sidecarSize = await fileSize(path + suffix);
      if (sidecarSize !== null) {
        body = path + suffix;
        bodySize = sidecarSize;
        contentEncoding = name;
        break;
      }
    }

    const extension = extname(path);
    const revalidated = /(index\.html|compression-manifest\.json|asset-cache-worker\.js)$/.test(path);
    const headers = {
      'Content-Type': MIME[extension] ?? 'application/octet-stream',
      'Content-Length': bodySize,
      'Cache-Control': revalidated ? 'no-cache' : 'public, max-age=31536000, immutable',
      Vary: 'Accept-Encoding',
    };
    if (contentEncoding) headers['Content-Encoding'] = contentEncoding;
    requests.push({ path: relative, bytes: bodySize, decodedBytes: size, encoding: contentEncoding });
    response.writeHead(200, headers);
    createReadStream(body).pipe(response);
  });

  await new Promise((done, fail) => {
    server.once('error', fail);
    server.listen(port, '127.0.0.1', done);
  });
  return {
    url: `http://127.0.0.1:${server.address().port}/`,
    requests,
    close: () =>
      new Promise((done) => {
        server.closeAllConnections?.();
        server.close(() => done());
      }),
  };
}
