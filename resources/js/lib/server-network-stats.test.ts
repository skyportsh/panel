import assert from 'node:assert/strict';
import test from 'node:test';

const {
    calculateNetworkRateBps,
    formatNetworkBytes,
    parseNetworkIoBytes,
    parseSizeToBytes,
} = await import(new URL('./server-network-stats.ts', import.meta.url).href);

test('formatNetworkBytes formats zero, invalid, and scaled binary units', () => {
    assert.equal(formatNetworkBytes(0), '0 B');
    assert.equal(formatNetworkBytes(-12), '0 B');
    assert.equal(formatNetworkBytes(Number.NaN), '0 B');
    assert.equal(formatNetworkBytes(Number.POSITIVE_INFINITY), '0 B');
    assert.equal(formatNetworkBytes(512), '512 B');
    assert.equal(formatNetworkBytes(1024), '1 KiB');
    assert.equal(formatNetworkBytes(1536), '1.5 KiB');
    assert.equal(formatNetworkBytes(120 * 1024), '120 KiB');
    assert.equal(formatNetworkBytes(5.5 * 1024 ** 2), '5.5 MiB');
    assert.equal(formatNetworkBytes(2 * 1024 ** 3), '2 GiB');
    assert.equal(formatNetworkBytes(1.25 * 1024 ** 4), '1.3 TiB');
});

test('parseSizeToBytes parses decimal and binary Docker size strings', () => {
    assert.equal(parseSizeToBytes('0B'), 0);
    assert.equal(parseSizeToBytes('456B'), 456);
    assert.equal(parseSizeToBytes('1.5kB'), 1500);
    assert.equal(parseSizeToBytes('1.5KiB'), 1536);
    assert.equal(parseSizeToBytes('2.5 MB'), 2_500_000);
    assert.equal(parseSizeToBytes('2 MiB'), 2 * 1024 ** 2);
    assert.equal(parseSizeToBytes('1 GB'), 1_000_000_000);
    assert.equal(parseSizeToBytes('1 GiB'), 1024 ** 3);
    assert.equal(parseSizeToBytes('1 TB'), 1_000_000_000_000);
    assert.equal(parseSizeToBytes('1 PB'), 1_000_000_000_000_000);
    assert.equal(parseSizeToBytes('--'), 0);
    assert.equal(parseSizeToBytes(undefined), 0);
});

test('parseNetworkIoBytes parses Docker NetIO rx / tx pairs', () => {
    assert.deepEqual(parseNetworkIoBytes('1.23kB / 456B'), {
        rxBytes: 1230,
        txBytes: 456,
    });
    assert.deepEqual(parseNetworkIoBytes('12.5MB / 3.4kB'), {
        rxBytes: 12_500_000,
        txBytes: 3400,
    });
    assert.deepEqual(parseNetworkIoBytes('0B / 0B'), {
        rxBytes: 0,
        txBytes: 0,
    });
    assert.deepEqual(parseNetworkIoBytes('-- / --'), {
        rxBytes: 0,
        txBytes: 0,
    });
    assert.deepEqual(parseNetworkIoBytes(undefined), {
        rxBytes: 0,
        txBytes: 0,
    });
});

test('calculateNetworkRateBps computes throughput and guards restarts', () => {
    assert.equal(calculateNetworkRateBps(1000, null, 2000), 0);
    assert.equal(
        calculateNetworkRateBps(5000, { at: 1000, totalBytes: 1000 }, 3000),
        2000,
    );
    // Container restarted and counters reset to a lower value
    assert.equal(
        calculateNetworkRateBps(200, { at: 1000, totalBytes: 5000 }, 3000),
        0,
    );
    // Same timestamp or out-of-order clock
    assert.equal(
        calculateNetworkRateBps(5000, { at: 3000, totalBytes: 1000 }, 3000),
        0,
    );
});
