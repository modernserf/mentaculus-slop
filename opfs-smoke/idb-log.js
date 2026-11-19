// The IndexedDB fallback binding (ADR-0051 decision 7): an async,
// transactional substrate behind the same harness protocol for engines
// without FileSystemSyncAccessHandle (Safari has never shipped it; iOS
// browsers are all WebKit regardless of badge). The whole log — same
// bytes, same frame format — lives in one record; one commit is one
// readwrite transaction, and the transaction's completion is the
// substrate's flush. Transactions request strict durability, the
// closest IDB analogue of the sync handle's flush, degrading to the
// engine default where unsupported.
(function () {
  'use strict';

  const DB_NAME = 'opfs-flush-smoke';
  const STORE = 'logs';
  const KEY = 'smoke.mntlog';
  let dbPromise = null;

  function available() {
    return typeof indexedDB !== 'undefined';
  }

  function openDb() {
    if (dbPromise) return dbPromise;
    dbPromise = new Promise((resolve, reject) => {
      const req = indexedDB.open(DB_NAME, 1);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains(STORE)) db.createObjectStore(STORE);
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error || new Error('idb open failed'));
      req.onblocked = () => reject(new Error('idb open blocked by another connection'));
    });
    return dbPromise;
  }

  function txDone(tx) {
    return new Promise((resolve, reject) => {
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error || new Error('idb transaction failed'));
      tx.onabort = () => reject(tx.error || new Error('idb transaction aborted'));
    });
  }

  function rw(db) {
    try {
      return db.transaction(STORE, 'readwrite', { durability: 'strict' });
    } catch {
      return db.transaction(STORE, 'readwrite');
    }
  }

  // null when no log exists yet.
  async function getBytes() {
    const db = await openDb();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(STORE, 'readonly');
      const req = tx.objectStore(STORE).get(KEY);
      req.onsuccess = () => resolve(req.result || null);
      req.onerror = () => reject(req.error || new Error('idb get failed'));
    });
  }

  // The commit: replace the record with the extended bytes; resolves
  // only once the transaction has durably completed.
  async function putBytes(bytes) {
    const db = await openDb();
    const tx = rw(db);
    tx.objectStore(STORE).put(bytes, KEY);
    await txDone(tx);
  }

  async function clearLog() {
    const db = await openDb();
    const tx = rw(db);
    tx.objectStore(STORE).delete(KEY);
    await txDone(tx);
  }

  self.IdbLog = { available, getBytes, putBytes, clearLog };
})();
