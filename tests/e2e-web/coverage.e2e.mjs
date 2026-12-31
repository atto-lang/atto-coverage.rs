/** Both coverage web consoles in real browsers, over a database written by the
 * real CLI from the checked-in compiler fixture. */
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { ENGINES, REPO, build, openPage, start } from './harness.mjs';

const TOKEN = 'e2e-'.padEnd(40, 'x');
const db = join(mkdtempSync(join(tmpdir(), 'atto-coverage-')), 'coverage.sqlite');
let cli, web, mapId;
before(() => {
  cli = build('cli/Cargo.toml', 'atto-coverage');
  web = build('web/Cargo.toml', 'atto-coverage-web');
  const imported = spawnSync(cli, ['import-map', db, join(REPO, 'tests/fixtures/actors.map.json')], { encoding: 'utf8' });
  assert.equal(imported.status, 0, imported.stderr);
  mapId = imported.stdout.trim();
});

async function serveCli(t) {
  const server = await start(cli, ['serve', '--db', db, '--port', '0'], /(http:\/\/127\.0\.0\.1:\d+)\//, { ATTO_WEB_TOKEN: TOKEN });
  t.after(server.stop);
  return server.match[1];
}
async function serveWeb(t) {
  const server = await start(web, [db, '0'], /Open (http:\/\/127\.0\.0\.1:\d+)\/ and paste session token: ([0-9a-f]{64})/);
  t.after(server.stop);
  return { origin: server.match[1], token: server.match[2] };
}
const text = (page, id, pattern) => page.waitForFunction(
  ([where, source]) => new RegExp(source).test(document.getElementById(where).textContent), [id, pattern.source], { timeout: 20_000 });

for (const engine of ENGINES) {
  test(engine + ': `atto-coverage serve` connects, lists the map and finds its uncovered sites', async t => {
    const origin = await serveCli(t);
    const page = await openPage(t, engine);
    await page.goto(origin + '/');
    assert.ok(await page.locator('#run').isDisabled(), 'nothing can run before connecting');
    await page.fill('#token', TOKEN);
    await page.click('#connect');
    await text(page, 'status', /Connected/);
    assert.equal(await page.locator('#token').inputValue(), '', 'the token does not stay on screen');

    await page.click('#run');
    await text(page, 'result', new RegExp(mapId));
    await page.fill('#query', `FROM coverage.uncovered WHERE map_id eq "${mapId}" LIMIT 30`);
    await page.press('#query', 'Control+Enter');
    await text(page, 'result', /Doubler\.receive/);
    assert.deepEqual(page.problems, []);
  });

  test(engine + ': `atto-coverage-web` connects from a pasted token and answers its own first example', async t => {
    const { origin, token } = await serveWeb(t);
    const page = await openPage(t, engine);
    await page.goto(origin + '/');
    await page.fill('#token', token);
    await page.click('#connect button');
    await text(page, 'status', /Connected/);
    assert.ok(await page.locator('#examples option').count() >= 2);
    await page.click('#run');
    await text(page, 'result', new RegExp(mapId));
    assert.deepEqual(page.problems, []);
  });
}

test('a wrong token is refused, and the right one still works afterwards', async t => {
  const origin = await serveCli(t);
  const page = await openPage(t, ENGINES[0]);
  await page.goto(origin + '/');
  await page.fill('#token', 'wrong'.padEnd(40, 'x'));
  await page.click('#connect');
  await text(page, 'status', /Connection failed/);
  assert.ok(await page.locator('#run').isDisabled());
  await page.fill('#token', TOKEN);
  await page.click('#connect');
  await text(page, 'status', /Connected/);
});

test('a bad query explains itself and does not end the session', async t => {
  const origin = await serveCli(t);
  const page = await openPage(t, ENGINES[0]);
  await page.goto(origin + '/');
  await page.fill('#token', TOKEN);
  await page.click('#connect');
  await text(page, 'status', /Connected/);
  for (const query of ['DROP TABLE maps', 'FROM coverage.nothing', 'FROM coverage.maps LIMIT 0', '<img src=x onerror=alert(1)>']) {
    await page.fill('#query', query);
    await page.click('#run');
    await text(page, 'result', /Query failed: ./);
  }
  assert.equal(await page.locator('img').count(), 0);
  await page.fill('#query', 'FROM coverage.maps LIMIT 30');
  await page.click('#run');
  await text(page, 'result', new RegExp(mapId));
  assert.deepEqual(page.problems, []);
});

test('a token in the page address connects at once and is removed from the address', async t => {
  const { origin, token } = await serveWeb(t);
  const page = await openPage(t, ENGINES[0]);
  await page.goto(origin + '/#' + token);
  await text(page, 'status', /Connected/);
  assert.equal(page.url(), origin + '/');
});

test('neither console answers a request that a different website could send', async t => {
  const cliOrigin = await serveCli(t);
  const { origin, token } = await serveWeb(t);
  const post = (url, headers, body) => fetch(url, { method: 'POST', body, headers: { 'content-type': 'application/json', ...headers } }).then(r => r.status);
  const auth = { authorization: 'Bearer ' + TOKEN };
  assert.equal(await post(cliOrigin + '/api/query', { ...auth, origin: cliOrigin }, '"FROM coverage.maps"'), 200);
  assert.equal(await post(cliOrigin + '/api/query', { ...auth, origin: 'http://attacker.test' }, '"FROM coverage.maps"'), 403);
  assert.equal(await post(cliOrigin + '/api/query', auth, '"FROM coverage.maps"'), 403);
  const query = JSON.stringify({ query: 'call list_coverage_maps' });
  assert.equal(await post(origin + '/api/v1/query', { authorization: 'Bearer ' + token, origin }, query), 200);
  assert.equal(await post(origin + '/api/v1/query', { authorization: 'Bearer ' + token, origin: 'http://attacker.test' }, query), 403);
  assert.equal(await post(origin + '/api/v1/query', { authorization: 'Bearer ' + token }, query), 403);
});
