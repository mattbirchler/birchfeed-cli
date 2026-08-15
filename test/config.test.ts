import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// Every test points BIRCHFEED_HOME at its own temp dir so nothing here can
// touch a real config or the real Keychain (getSecret is bypassed by never
// running on-darwin store paths: storeToken falls through to the file when
// setSecret fails, and these tests only assert the file layer via env).
import { normalizeServerUrl, loadConfig, saveConfig, getToken, configPath } from '../src/config.ts';

function withTempHome<T>(fn: () => T): T {
  const dir = mkdtempSync(join(tmpdir(), 'birchfeed-test-'));
  const prev = process.env['BIRCHFEED_HOME'];
  process.env['BIRCHFEED_HOME'] = dir;
  try {
    return fn();
  } finally {
    if (prev === undefined) delete process.env['BIRCHFEED_HOME'];
    else process.env['BIRCHFEED_HOME'] = prev;
    rmSync(dir, { recursive: true, force: true });
  }
}

test('normalizeServerUrl accepts what a person would paste', () => {
  assert.equal(normalizeServerUrl('birchfeed.app'), 'https://birchfeed.app');
  assert.equal(normalizeServerUrl('https://birchfeed.app/'), 'https://birchfeed.app');
  assert.equal(normalizeServerUrl('https://birchfeed.app/stream?folder=3'), 'https://birchfeed.app');
  assert.equal(normalizeServerUrl('http://localhost:3000/settings'), 'http://localhost:3000');
  assert.equal(normalizeServerUrl('  birchfeed.app  '), 'https://birchfeed.app');
});

test('normalizeServerUrl rejects non-URLs', () => {
  assert.throws(() => normalizeServerUrl(''));
  assert.throws(() => normalizeServerUrl('   '));
  assert.throws(() => normalizeServerUrl('not a url'));
});

test('config round-trips and the file is private', () => {
  withTempHome(() => {
    assert.equal(loadConfig(), null);
    saveConfig({ serverUrl: 'https://birchfeed.app', token: 'bf_test' });
    const loaded = loadConfig();
    assert.deepEqual(loaded, { serverUrl: 'https://birchfeed.app', token: 'bf_test' });
    const mode = statSync(configPath()).mode & 0o777;
    assert.equal(mode, 0o600);
  });
});

test('a corrupt config file reads as absent, not as a crash', () => {
  withTempHome(() => {
    saveConfig({ serverUrl: 'https://birchfeed.app' });
    writeFileSync(configPath(), 'not json');
    assert.equal(loadConfig(), null);
  });
});

test('BIRCHFEED_TOKEN wins over everything', () => {
  withTempHome(() => {
    const prev = process.env['BIRCHFEED_TOKEN'];
    process.env['BIRCHFEED_TOKEN'] = 'bf_env';
    try {
      assert.equal(getToken({ serverUrl: 'x', token: 'bf_file' }), 'bf_env');
    } finally {
      if (prev === undefined) delete process.env['BIRCHFEED_TOKEN'];
      else process.env['BIRCHFEED_TOKEN'] = prev;
    }
  });
});

test('the config file token is the fallback', () => {
  withTempHome(() => {
    // On a dev Mac the Keychain may hold a real token, which would shadow the
    // file and make this test see the developer's account. Only assert the
    // file path where the store cannot answer.
    if (process.platform === 'darwin') return;
    assert.equal(getToken({ serverUrl: 'x', token: 'bf_file' }), 'bf_file');
    assert.equal(getToken(null), null);
  });
});
