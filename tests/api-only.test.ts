import { expect, test } from 'bun:test';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { brotliCompressSync, gzipSync } from 'node:zlib';
import { startApi, openDb } from './backend';

test('the API serves the built web app next to /api, with immutable bundles', async () => {
  const web = mkdtempSync(join(tmpdir(), 'cubix-web-'));
  const db = openDb();
  try {
    mkdirSync(join(web, 'build'));
    writeFileSync(join(web, 'index.html'), '<div id="root"></div>');
    writeFileSync(join(web, 'sw.js'), 'self');
    writeFileSync(join(web, 'build/main-abc.js'), 'console.log(1)');
    writeFileSync(join(web, 'build/main-abc.js.gz'), gzipSync('console.log(1)'));
    const api = startApi(db.path, { CUBIX_WEB_DIR: web });
    const get = (path: string, headers: Record<string, string> = {}) => api.handle(new Request('http://localhost' + path, { headers }));
    expect((await get('/api/health')).status).toBe(200);
    expect((await get('/api/health')).headers.get('cache-control')).toBe('no-store');
    expect((await get('/api/unknown')).headers.get('content-type')).toContain('application/json');
    const page = await get('/');
    expect(page.status).toBe(200);
    expect(page.headers.get('content-type')).toContain('text/html');
    expect(page.headers.get('cache-control')).toBe('no-cache');
    expect(await page.text()).toContain('id="root"');
    expect((await get('/sw.js')).headers.get('cache-control')).toBe('no-cache');
    const bundle = await get('/build/main-abc.js', { 'accept-encoding': 'gzip' });
    expect(bundle.status).toBe(200);
    expect(bundle.headers.get('cache-control')).toContain('immutable');
    expect(bundle.headers.get('content-encoding')).toBe('gzip');
    // The app's pages written ahead of time, in their language, stored with Brotli only; else the app's page.
    mkdirSync(join(web, 'pages/fr/algorithms'), { recursive: true });
    mkdirSync(join(web, 'pages/en'), { recursive: true });
    writeFileSync(join(web, 'pages/fr/algorithms/OLL 21.html.br'), brotliCompressSync('<title>OLL 21 fr</title>'));
    writeFileSync(join(web, 'pages/en/timer@444.html.br'), brotliCompressSync('<title>4x4 timer</title>'));
    const prerendered = await get('/fr/algorithms/OLL%2021?puzzle=333', { 'accept-encoding': 'gzip, deflate, br' });
    expect(prerendered.status).toBe(200);
    expect(prerendered.headers.get('content-encoding')).toBe('br');
    expect(prerendered.headers.get('content-type')).toContain('text/html');
    // fetch decompresses the body itself.
    expect(await prerendered.text()).toContain('OLL 21 fr');
    const timer = await get('/timer?puzzle=444&step=2', { 'accept-encoding': 'gzip, br' });
    expect(timer.headers.get('content-encoding')).toBe('br');
    expect(await timer.text()).toContain('4x4 timer');
    // A client without Brotli gets the app's page, which draws the same page itself.
    const gzipOnly = await get('/timer?puzzle=444', { 'accept-encoding': 'gzip' });
    expect(await gzipOnly.text()).toContain('id="root"');
    for (const path of ['/timer', '/de/community/groups', '/login?redirect=%2Fprofile', '/algorithms/OLL%2021']) {
      const shell = await get(path);
      expect(shell.status, path).toBe(200);
      expect(await shell.text(), path).toContain('id="root"');
    }
    // An app address with a trailing slash moves for good to the one without (api/src/web.rs).
    const slash = await api.handle(new Request('http://localhost/algorithms/', { redirect: 'manual' }));
    expect(slash.status).toBe(301);
    expect(slash.headers.get('location')).toBe('/algorithms');
    for (const path of ['/aaaaadmin', '/build/missing.js', '/algorithms/..%2F..%2Findex.html', '/fr/nothing']) {
      const response = await get(path);
      expect(response.status, path).toBe(404);
      expect(response.headers.get('content-type') ?? '', path).not.toContain('text/html');
    }
  } finally {
    db.db.close();
    rmSync(web, { recursive: true, force: true });
  }
});

test('without a web build the server answers the API only', async () => {
  const db = openDb();
  try {
    const api = startApi(db.path, { CUBIX_WEB_DIR: join(tmpdir(), 'cubix-no-web-build') });
    expect((await api.handle(new Request('http://localhost/api/health'))).status).toBe(200);
    expect((await api.handle(new Request('http://localhost/'))).status).toBe(404);
  } finally {
    db.db.close();
  }
});
