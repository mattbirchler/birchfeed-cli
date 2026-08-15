import { test } from 'node:test';
import assert from 'node:assert/strict';
import { saveErrorText } from '../src/quickreads.ts';
import { ApiError } from '../src/api.ts';

test('server codes become the shared sentences', () => {
  assert.equal(
    saveErrorText(new ApiError('server', 'not_connected', 'x')),
    'Connect Quick Reads in Birchfeed Settings first.',
  );
  assert.equal(
    saveErrorText(new ApiError('server', 'quickreads_unavailable', 'x')),
    'Could not reach Quick Reads. Try again in a moment.',
  );
});

test('an unknown code or a dropped connection gets the general apology', () => {
  assert.equal(saveErrorText(new ApiError('server', 'mystery_code', 'x')), 'Could not save to Quick Reads.');
  assert.equal(saveErrorText(new ApiError('network', null, 'x')), 'Could not save to Quick Reads.');
  assert.equal(saveErrorText(new Error('boom')), 'Could not save to Quick Reads.');
});
