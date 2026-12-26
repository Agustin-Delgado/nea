// Signs an update package and writes latest.json, as examples/sign.rs does,
// with nothing but Node: no package is installed and nothing is compiled.
// The release workflow uses it, so that the job that holds the private key
// never runs the code of a dependency.
//
//     node tools/sign-update.mjs <package> <private key file> --version <x.y.z>
//         [--url <address>] [--out <latest.json>] [--check-key]
//
// The message is the one of src/update_sign.rs: DOMAIN, the version, a line
// feed, and the bytes of the package.

import { createPrivateKey, createPublicKey, sign, verify } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');

/** What comes before 32 raw bytes in the DER of an Ed25519 key (RFC 8410). */
const PRIVATE_DER = Buffer.from('302e020100300506032b657004220420', 'hex');
const PUBLIC_DER = Buffer.from('302a300506032b6570032100', 'hex');

function fail(message) {
  console.error(message);
  process.exit(1);
}

/** 32 bytes written as hexadecimal, as `examples/keygen.rs` writes a key. */
function key(text, what) {
  const hex = text.trim();
  if (!/^[0-9a-f]{64}$/i.test(hex)) fail(`${what} must be 32 bytes in hexadecimal`);
  return Buffer.from(hex, 'hex');
}

/** Read from the Rust source, so that the two can never disagree. */
function domain() {
  const source = readFileSync(join(root, 'src/update_sign.rs'), 'utf8');
  const found = source.match(/pub const DOMAIN: &\[u8\] = b"([\w-]+)\\n";/);
  if (!found) fail('cannot find DOMAIN in src/update_sign.rs');
  return `${found[1]}\n`;
}

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    version: { type: 'string' },
    url: { type: 'string' },
    out: { type: 'string' },
    'check-key': { type: 'boolean', default: false },
  },
});
const [packagePath, keyPath] = positionals;
if (positionals.length !== 2 || !values.version) {
  fail('usage: node tools/sign-update.mjs <package> <private key> --version x.y.z [--url url] [--out latest.json] [--check-key]');
}
const version = values.version.trim().replace(/^v/i, '');
if (!/^\d+(\.\d+)*$/.test(version)) fail(`invalid version: ${version} (expected 1.2.3)`);

const seed = key(readFileSync(keyPath, 'utf8'), 'the private key');
const secret = createPrivateKey({ key: Buffer.concat([PRIVATE_DER, seed]), format: 'der', type: 'pkcs8' });
const file = readFileSync(packagePath);
const message = Buffer.concat([Buffer.from(domain() + version + '\n'), file]);
const signature = sign(null, message, secret);

// The key check comes before the manifest: a release must never publish a
// package that the installed copies reject.
const embedded = key(readFileSync(join(root, 'keys/update-public.hex'), 'utf8'), 'keys/update-public.hex');
const installed = createPublicKey({ key: Buffer.concat([PUBLIC_DER, embedded]), format: 'der', type: 'spki' });
if (!verify(null, message, installed, signature)) {
  const text = 'this key is not the key in keys/update-public.hex: the installed copies reject the package';
  if (values['check-key']) fail(text);
  console.error(`warning: ${text}`);
}

const out = values.out ?? join(dirname(packagePath), 'latest.json');
const manifest = {
  version,
  url: values.url ?? basename(packagePath),
  size: file.length,
  signature: signature.toString('hex'),
};
writeFileSync(out, `${JSON.stringify(manifest, null, 2)}\n`);
console.log(out);
