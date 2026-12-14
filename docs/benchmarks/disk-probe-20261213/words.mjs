// node words.mjs <words.idx>...: SWWRD004 sections, record parts, and sizes
// under front-coded words and 128-gap bitpacked (or bitmap) slot lists.
import fs from 'node:fs';
const u64 = (b, at) => Number(b.readBigUInt64LE(at));
const varint = (b, st) => { let v = 0, shift = 0; for (;;) { const x = b[st.at++]; v += (x & 0x7f) * 2 ** shift; if (x < 0x80) return v; shift += 7; } };
const vlen = (v) => { let n = 1; while (v >= 0x80) { v = Math.floor(v / 128); n++; } return n; };
const tot = {};
const add = (k, v) => { tot[k] = (tot[k] || 0) + v; };
for (const file of process.argv.slice(2)) {
  const b = fs.readFileSync(file);
  if (b.toString('latin1', 0, 8) !== 'SWWRD004') throw new Error('magic ' + file);
  const slots = u64(b, 48), tokens = u64(b, 56), offOffsets = u64(b, 80), offPost = u64(b, 88), offDir = u64(b, 96), end = u64(b, 104);
  add('file', b.length); add('header', 128); add('records', offOffsets - 128); add('offset_table', offPost - offOffsets);
  add('gram_postings', offDir - offPost); add('gram_directory', end - offDir); add('tail', b.length - end);
  add('tokens', tokens); add('slots_bound', slots);
  const offs = [];
  for (let i = 0; i <= tokens; i++) offs.push(b.readUInt32LE(offOffsets + i * 4));
  let prev = Buffer.alloc(0);
  for (let i = 0; i < tokens; i++) {
    const st = { at: 128 + offs[i] }, stop = 128 + offs[i + 1];
    const len = varint(b, st); add('word_len_varint', vlen(len));
    const text = b.subarray(st.at, st.at + len); st.at += len; add('word_text', len);
    let p = 0; while (p < prev.length && p < text.length && prev[p] === text[p]) p++;
    add('front_coded_text', len - p + vlen(p)); prev = Buffer.from(text);
    const before = st.at; const count = varint(b, st); add('count_varint', st.at - before);
    const s0 = st.at; const gaps = [];
    for (let k = 0; k < count; k++) gaps.push(varint(b, st));
    add('slot_varints', st.at - s0);
    if (st.at !== stop) throw new Error('record end ' + i);
    add(count === 1 ? 'words_df1' : count < 128 ? 'words_df2_127' : 'words_df128plus', 1);
    add(count === 1 ? 'slot_bytes_df1' : count < 128 ? 'slot_bytes_df2_127' : 'slot_bytes_df128plus', st.at - s0);
    // Bitpacked: per 128 gaps, one width byte + n*width bits; a bitmap if smaller.
    let packed = 0;
    for (let k = 0; k < gaps.length; k += 128) {
      const block = gaps.slice(k, k + 128); let w = 0; for (const g of block) w = Math.max(w, Math.ceil(Math.log2(g + 1)));
      packed += 1 + Math.ceil(block.length * w / 8);
    }
    const best = count < 16 ? st.at - s0 : Math.min(packed, Math.ceil(slots / 8));
    add('slots_bitpacked_or_bitmap', best);
  }
}
for (const [k, v] of Object.entries(tot)) console.log(k.padEnd(28), String(v).padStart(12), k.match(/df|tokens|slots_bound/) ? '' : (v / 1e6).toFixed(2) + ' MB');
