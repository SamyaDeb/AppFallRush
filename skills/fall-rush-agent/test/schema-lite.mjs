// A small JSON Schema (2020-12) checker for the keywords services/arena-gateway/schema/stateview.json uses: $ref,
// type, enum, const, required, properties, additionalProperties: false, allOf + unevaluatedProperties: false, items,
// maxItems, minimum, maximum, maxLength, pattern, oneOf. Enough to hold the harness's views to the gateway contract
// without an npm dependency. Returns a list of error strings.
export function check(root, schema, v, path = '$', errs = []) {
  const resolve = (s) => (s.$ref ? resolve(s.$ref.split('/').slice(1).reduce((o, k) => o[k], root)) : s);
  const s = resolve(schema);
  const typeOk = (t) => {
    switch (t) {
      case 'null': return v === null;
      case 'array': return Array.isArray(v);
      case 'object': return v !== null && typeof v === 'object' && !Array.isArray(v);
      case 'integer': return Number.isInteger(v);
      case 'number': return typeof v === 'number' && Number.isFinite(v);
      default: return typeof v === t;
    }
  };
  if (s.oneOf) {
    const ok = s.oneOf.filter((x) => check(root, x, v, path, []).length === 0).length;
    if (ok !== 1) errs.push(`${path}: matches ${ok} of oneOf`);
  }
  if (s.type && ![].concat(s.type).some(typeOk)) return errs.push(`${path}: not ${[].concat(s.type).join('|')}`), errs;
  if (s.enum && !s.enum.includes(v)) errs.push(`${path}: ${JSON.stringify(v)} not in enum`);
  if ('const' in s && s.const !== v) errs.push(`${path}: not ${JSON.stringify(s.const)}`);
  if (typeof v === 'number') {
    if (s.minimum !== undefined && v < s.minimum) errs.push(`${path}: < ${s.minimum}`);
    if (s.maximum !== undefined && v > s.maximum) errs.push(`${path}: > ${s.maximum}`);
  }
  if (typeof v === 'string') {
    if (s.maxLength !== undefined && v.length > s.maxLength) errs.push(`${path}: longer than ${s.maxLength}`);
    if (s.pattern && !new RegExp(s.pattern, 'u').test(v)) errs.push(`${path}: does not match ${s.pattern}`);
  }
  if (Array.isArray(v)) {
    if (s.maxItems !== undefined && v.length > s.maxItems) errs.push(`${path}: more than ${s.maxItems} items`);
    if (s.items) v.forEach((x, i) => check(root, s.items, x, `${path}[${i}]`, errs));
  }
  if (v !== null && typeof v === 'object' && !Array.isArray(v)) {
    const parts = [s, ...(s.allOf ?? []).map(resolve)];
    const props = Object.assign({}, ...parts.map((p) => p.properties ?? {}));
    for (const p of parts) for (const k of p.required ?? []) if (!(k in v)) errs.push(`${path}: missing ${k}`);
    for (const [k, x] of Object.entries(v)) {
      if (props[k]) check(root, props[k], x, `${path}.${k}`, errs);
      else if (s.additionalProperties === false || s.unevaluatedProperties === false) errs.push(`${path}: unexpected ${k}`);
      else if (s.additionalProperties && typeof s.additionalProperties === 'object') check(root, s.additionalProperties, x, `${path}.${k}`, errs);
    }
  }
  return errs;
}
