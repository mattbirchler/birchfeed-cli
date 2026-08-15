import { test } from 'node:test';
import assert from 'node:assert/strict';
import { parseArgs } from '../src/cli.ts';

test('bare invocation is the stream', () => {
  const { command, error } = parseArgs([]);
  assert.equal(command, 'stream');
  assert.equal(error, null);
});

test('subcommands and flags parse together', () => {
  const { command, flags, error } = parseArgs(['stream', '--once', '--json', '--folder', '3']);
  assert.equal(command, 'stream');
  assert.equal(flags.once, true);
  assert.equal(flags.json, true);
  assert.equal(flags.folder, '3');
  assert.equal(error, null);
});

test('auth takes --server and --token', () => {
  const { command, flags } = parseArgs(['auth', '--server', 'localhost:3000', '--token', 'bf_x']);
  assert.equal(command, 'auth');
  assert.equal(flags.server, 'localhost:3000');
  assert.equal(flags.token, 'bf_x');
});

test('-h and --version resolve to commands', () => {
  assert.equal(parseArgs(['-h']).command, 'help');
  assert.equal(parseArgs(['--version']).command, 'version');
});

test('a flag missing its value is an error, not a crash', () => {
  const { error } = parseArgs(['--folder']);
  assert.notEqual(error, null);
});

test('unknown options are refused', () => {
  const { error } = parseArgs(['--nope']);
  assert.notEqual(error, null);
});
