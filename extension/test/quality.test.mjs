import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');

test('combined Display choices replace numeric quality and add explicit lossless modes', () => {
  for (const value of ['color-low', 'color-medium', 'color-high', 'color-lossless', 'grayscale-lossless']) {
    assert.equal((html.match(new RegExp(`<option value="${value}"`, 'g')) ?? []).length, 2);
  }
  assert.doesNotMatch(html, /<option value="(?:2|6|9|auto)"/i);
  assert.match(html, /<option value="color-lossless">Color — Lossless<\/option>/);
  assert.match(html, /<option value="grayscale-lossless">Grayscale — Lossless<\/option>/);
});

test('Auto and Very Low choices exist in both toolbars', () => {
  for (const [value, label] of [
    ['color-auto', 'Color — Auto'],
    ['color-very-low', 'Color — Very Low']
  ]) {
    assert.equal((html.match(new RegExp(`<option value="${value}">${label}<\\/option>`, 'g')) ?? []).length, 2);
  }
  // Auto appears first: it is the recommended default choice.
  const first = html.indexOf('<option value="color-auto"');
  const firstStatic = html.indexOf('<option value="color-very-low"');
  const firstLow = html.indexOf('<option value="color-low"');
  assert.ok(first >= 0 && firstStatic > first && firstLow > firstStatic);
});
