'use strict';
const test = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { topLevelDefs, scanComposables, composableItems, tomlItems } = require('../src/completion');

function project() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tea-comp-'));
  fs.mkdirSync(path.join(dir, 'composables/network'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'composables/greeting.hy'), 'def greeting(name: str) -> str:\n    return name\n\ndef _hidden():\n    pass\n');
  fs.writeFileSync(path.join(dir, 'composables/network/reuse_tcp.py'), 'async def connect(host: str, port: int):\n    pass\n');
  return dir;
}

test('only column-0 defs are composables', () => {
  assert.deepStrictEqual(topLevelDefs('def a(x):\n    def inner(y):\n        pass\nasync def b():\n  pass\n').map((d) => d[0]), ['a', 'b']);
});
test('addresses and shorthand', () => {
  const list = scanComposables(project());
  assert.deepStrictEqual(list.map((c) => c.address), ['greeting.greeting', 'network.reuse_tcp.connect']);
  assert.strictEqual(list[0].short, 'greeting');
  assert.strictEqual(list[1].short, null);
});
test('run context ranks composables first', () => {
  const items = composableItems(project(), 'x = run gr');
  assert.ok(items.some((i) => i.label === 'greeting') && items.some((i) => i.label === 'greeting.greeting'));
  assert.ok(items[0].sortText.startsWith('0'));
});
test('hydro.toml sections, keys, values', () => {
  const text = '[project]\nname = "a"\n\n[types]\nmode = \n[targets.dev]\n\n';
  assert.ok(tomlItems(text, 2, 0).some((i) => i.label === 'semantics'));
  assert.ok(tomlItems(text, 2, 0).some((i) => i.label === '[types]'));
  assert.ok(tomlItems(text, 4, 7).some((i) => i.label === '"implied"'));
  assert.ok(tomlItems(text, 6, 0).some((i) => i.label === 'output'));
  assert.ok(tomlItems('[', 0, 1).some((i) => i.label === 'app'));
});
