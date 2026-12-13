export type NetworkIoBytes = {
    rxBytes: number;
    txBytes: number;
};

export type NetworkSample = {
    at: number;
    totalBytes: number;
};

const NETWORK_BYTE_UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'] as const;

export function formatNetworkBytes(bytes: number): string {
    if (!Number.isFinite(bytes) || bytes <= 0) {
        return '0 B';
    }

    let value = bytes;
    let unitIndex = 0;

    while (value >= 1024 && unitIndex < NETWORK_BYTE_UNITS.length - 1) {
        value /= 1024;
        unitIndex += 1;
    }

    const formatted =
        unitIndex === 0
            ? Math.round(value).toString()
            : value.toFixed(value >= 100 ? 0 : 1).replace(/\.0$/, '');

    return `${formatted} ${NETWORK_BYTE_UNITS[unitIndex]}`;
}

export function parseSizeToBytes(value: string | undefined): number {
    const match = value?.trim().match(/([\d.]+)\s*([KMGTP]?i?B|B)/i);

    if (!match) {
        return 0;
    }

    const amount = Number.parseFloat(match[1] ?? '0');

    if (!Number.isFinite(amount) || amount < 0) {
        return 0;
    }

    switch ((match[2] ?? 'B').toUpperCase()) {
        case 'B':
            return amount;
        case 'KB':
            return amount * 1000;
        case 'KIB':
            return amount * 1024;
        case 'MB':
            return amount * 1000 ** 2;
        case 'MIB':
            return amount * 1024 ** 2;
        case 'GB':
            return amount * 1000 ** 3;
        case 'GIB':
            return amount * 1024 ** 3;
        case 'TB':
            return amount * 1000 ** 4;
        case 'TIB':
            return amount * 1024 ** 4;
        case 'PB':
            return amount * 1000 ** 5;
        case 'PIB':
            return amount * 1024 ** 5;
        default:
            return 0;
    }
}

export function parseNetworkIoBytes(value: string | undefined): NetworkIoBytes {
    const [rx, tx] = (value ?? '').split('/');

    return {
        rxBytes: parseSizeToBytes(rx),
        txBytes: parseSizeToBytes(tx),
    };
}

export function calculateNetworkRateBps(
    currentTotalBytes: number,
    previous: NetworkSample | null | undefined,
    now: number,
): number {
    if (!previous || !Number.isFinite(currentTotalBytes)) {
        return 0;
    }

    const elapsedSeconds = (now - previous.at) / 1000;
    const deltaBytes = currentTotalBytes - previous.totalBytes;

    if (elapsedSeconds <= 0 || deltaBytes < 0) {
        return 0;
    }

    return deltaBytes / elapsedSeconds;
}
