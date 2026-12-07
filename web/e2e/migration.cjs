// The v1 → v2 substrate migration (ADR-0096): a legacy whole-blob database
// upgrades in place — the blob splits into per-frame records inside the
// versionchange transaction, the machine replays identically. The walk:
// boot fresh (v2 records), read the record count back, then — in one page
// evaluate, so the blob never crosses the harness boundary — rebuild the
// exact bytes a v1 worker would have stored (the records' concatenation)
// and reseed them as v1's whole-blob record, from a dead page on the same
// origin (the 404 body — no app scripts). Reload the app so the worker
// hits the upgrade, and require the migrated replay's canvas to match the
// fresh boot's, record for record.
'use strict';

const {
  start,
  stop,
  check,
  sleep,
  waitForReady,
  canvasData,
  waitForSettled,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    // 1. Fresh boot — the v2 substrate records one record per stored unit.
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);
    const data1 = await canvasData(page);

    // 2. Read the record count back (the page shares the origin's database;
    // the record bytes themselves stay in the page — the harness boundary
    // does not carry ArrayBuffers).
    const freshCount = await page.evaluate(async () => {
      const db = await new Promise((resolve, reject) => {
        const req = indexedDB.open('mentaculus', 2);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      const vals = await new Promise((resolve, reject) => {
        const r = db
          .transaction('frames')
          .objectStore('frames')
          .getAll(IDBKeyRange.bound(['default'], ['default', Number.MAX_SAFE_INTEGER]));
        r.onsuccess = () => resolve(r.result);
        r.onerror = () => reject(r.error);
      });
      db.close();
      return { count: vals.length, magic0: vals[0] ? new Uint8Array(vals[0])[0] : -1 };
    });
    check(
      state,
      'fresh v2 boot stores per-unit records (magic first)',
      freshCount.count > 1 && freshCount.magic0 === 0x4d /* M */,
    );

    // 3. Reseed as v1 from a dead page on the same origin — the SharedWorker
    // of step 1 dies with its last port; the 404 body carries no app
    // scripts, so nothing races the seeding. deleteDatabase can block
    // briefly on the dying worker's connection: retry around it. The blob
    // is the records' concatenation, rebuilt in-page.
    await page.goto(state.url.replace(/index\.html$/, '__seed__'));
    const seeded = await page.evaluate(
      async ({ machine, expectCount }) => {
        const readBlob = async () => {
          const db = await new Promise((resolve, reject) => {
            const req = indexedDB.open('mentaculus', 2);
            req.onsuccess = () => resolve(req.result);
            req.onerror = () => reject(req.error);
          });
          const vals = await new Promise((resolve, reject) => {
            const r = db.transaction('frames').objectStore('frames').getAll();
            r.onsuccess = () => resolve(r.result);
            r.onerror = () => reject(r.error);
          });
          db.close();
          const out = new Uint8Array(vals.reduce((a, v) => a + v.byteLength, 0));
          let off = 0;
          for (const v of vals) {
            out.set(new Uint8Array(v), off);
            off += v.byteLength;
          }
          return { count: vals.length, blob: out.buffer };
        };
        const seedOnce = async () => {
          const { count, blob } = await readBlob();
          if (count !== expectCount) throw new Error(`record count moved: ${count}`);
          await new Promise((resolve, reject) => {
            const del = indexedDB.deleteDatabase('mentaculus');
            const timer = setTimeout(() => reject(new Error('deleteDatabase blocked')), 500);
            del.onsuccess = () => {
              clearTimeout(timer);
              resolve();
            };
            del.onerror = () => {
              clearTimeout(timer);
              reject(del.error);
            };
            del.onblocked = () => {}; // the timeout drives the retry
          });
          await new Promise((resolve, reject) => {
            const req = indexedDB.open('mentaculus', 1);
            req.onupgradeneeded = () => req.result.createObjectStore('logs');
            req.onsuccess = () => {
              const d = req.result;
              const tx = d.transaction('logs', 'readwrite');
              tx.objectStore('logs').put(blob, machine);
              tx.oncomplete = () => {
                d.close();
                resolve();
              };
              tx.onerror = () => reject(tx.error);
            };
            req.onerror = () => reject(req.error);
          });
          return count;
        };
        for (let i = 0; i < 25; i++) {
          try {
            return await seedOnce();
          } catch (_) {
            await new Promise((r) => setTimeout(r, 200));
          }
        }
        return 0;
      },
      { machine: 'default', expectCount: freshCount.count },
    );
    check(
      state,
      'v1 shape seeded (one whole-blob record)',
      seeded === freshCount.count,
      `seeded ${seeded} of ${freshCount.count} records`,
    );

    // 4. Reload the app: the worker opens the v1 database, the upgrade
    // migrates, and the replayed machine must paint the fresh boot's
    // canvas — byte for byte.
    await page.goto(state.url);
    await waitForReady(page, 40000);
    await waitForSettled(page);
    const data2 = await canvasData(page);
    check(state, 'migrated replay matches the fresh boot canvas', data2 === data1);

    const migrated = await page.evaluate(async () => {
      const db = await new Promise((resolve, reject) => {
        const req = indexedDB.open('mentaculus', 2);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      const names = [...db.objectStoreNames];
      const count = await new Promise((resolve, reject) => {
        const r = db.transaction('frames').objectStore('frames').count();
        r.onsuccess = () => resolve(r.result);
        r.onerror = () => reject(r.error);
      });
      db.close();
      return { names, count };
    });
    check(
      state,
      'post-migration shape: v2 records, the logs store gone',
      migrated.names.includes('frames') &&
        !migrated.names.includes('logs') &&
        migrated.count === freshCount.count,
    );
  } catch (e) {
    check(state, 'probe threw', false, e.message);
  } finally {
    await sleep(200);
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
