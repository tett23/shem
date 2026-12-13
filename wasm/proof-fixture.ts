// A small ICC output profile for testing the soft-proof ABI (docs/adr/0086).

const bytes = (text: string): Uint8Array => new TextEncoder().encode(text);

function table(forward: boolean): Uint8Array {
  const [inputs, outputs] = forward ? [4, 3] : [3, 4];
  const vertices = 1 << inputs;
  const table = new Uint8Array(
    52 + (inputs * 2 + vertices * outputs + outputs * 2) * 2,
  );
  const data = new DataView(table.buffer);
  table.set(bytes("mft2"), 0);
  table.set([inputs, outputs, 2], 8);
  for (const at of [12, 28, 44]) data.setUint32(at, 65536);
  data.setUint16(48, 2);
  data.setUint16(50, 2);
  let at = 52;
  for (let channel = 0; channel < inputs; channel++) {
    data.setUint16(at + 2, 65535);
    at += 4;
  }
  for (let vertex = 0; vertex < vertices; vertex++) {
    for (let channel = 0; channel < outputs; channel++) {
      const high = (vertex & (1 << (inputs - 1 - channel % inputs))) !== 0;
      data.setUint16(at, !forward && vertex === 0 ? 8192 : high ? 65535 : 0);
      at += 2;
    }
  }
  for (let channel = 0; channel < outputs; channel++) {
    data.setUint16(at + 2, 65535);
    at += 4;
  }
  return table;
}

export function proofProfile(): Uint8Array {
  const media = new Uint8Array(20);
  media.set(bytes("XYZ "));
  const white = new DataView(media.buffer);
  white.setUint32(8, 0xf000);
  white.setUint32(12, 0x10000);
  white.setUint32(16, 0xc000);
  const tags = [
    { name: "A2B1", bytes: table(true) },
    { name: "B2A1", bytes: table(false) },
    { name: "wtpt", bytes: media },
  ];
  const tableEnd = 132 + tags.length * 12;
  const padded = (n: number) => (n + 3) & ~3;
  const profile = new Uint8Array(
    tableEnd + tags.reduce((n, t) => n + padded(t.bytes.length), 0),
  );
  const data = new DataView(profile.buffer);
  data.setUint32(0, profile.length);
  profile[8] = 4;
  profile.set(bytes("prtrCMYKXYZ "), 12);
  profile.set(bytes("acsp"), 36);
  data.setUint32(128, tags.length);
  let offset = tableEnd;
  for (const [index, tag] of tags.entries()) {
    const at = 132 + index * 12;
    profile.set(bytes(tag.name), at);
    data.setUint32(at + 4, offset);
    data.setUint32(at + 8, tag.bytes.length);
    profile.set(tag.bytes, offset);
    offset += padded(tag.bytes.length);
  }
  return profile;
}

export function proofPdf(): Uint8Array {
  const content = ".125 .125 .125 .125 k 0 0 1 1 re f";
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 1] /Contents 4 0 R >>",
    `<< /Length ${content.length} >>\nstream\n${content}\nendstream`,
  ];
  let pdf = "%PDF-1.7\n";
  const positions = objects.map((object, index) => {
    const at = pdf.length;
    pdf += `${index + 1} 0 obj\n${object}\nendobj\n`;
    return at;
  });
  const xref = pdf.length;
  pdf += "xref\n0 5\n0000000000 65535 f \n";
  for (const at of positions) {
    pdf += `${String(at).padStart(10, "0")} 00000 n \n`;
  }
  pdf += `trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return bytes(pdf);
}
