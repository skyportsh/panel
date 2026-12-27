import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

test('the read-only file menu links directly to the selected file download', () => {
    const page = readFileSync(new URL('./files.tsx', import.meta.url), 'utf8');
    const menu = page.slice(page.indexOf('rowMenu='));
    const readActions = menu.slice(0, menu.indexOf('{canUpdate ?'));
    const fileAction = readActions.split("entry.kind === 'file' ? (")[1];

    assert.ok(fileAction);
    assert.match(fileAction, /<DropdownMenuItem\s+asChild/);
    assert.match(fileAction, /<a\s+href=\{download\.url\(server\.id,/);
    assert.match(fileAction, /query: \{ path: entry\.path \}/);
    assert.match(fileAction, /Download\s*<\/a>/);
});
