#!/usr/bin/env node
// W6 identity check (hard rule: the main game's WebGL build stays byte-for-byte the same). Source level, like the mobile
// session's (docs/proof/A11-mobile.md "WebGL unchanged"): W6 only ADDS files, and everything it adds under client-unity is
// either editor-only, or compiled / linked only with FALLRUSH_ARENA (set by ArenaBuild via extraScriptingDefines, never in
// ProjectSettings), or not in any main-build scene list.
//   node tools/arena-frames/w6-identity.mjs [base=arena]      exit 0 = identical by construction, 1 = a violation
import { execFileSync } from 'node:child_process';
import { readFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';

const base = process.argv[2] || 'arena';
const root = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim();
const diff = execFileSync('git', ['diff', '--name-status', `${base}...HEAD`, '--', 'client-unity'], { cwd: root, encoding: 'utf8' }).trim();
const rows = diff ? diff.split('\n').map((l) => l.split('\t')) : [];
const bad = [], ok = [];
const read = (p) => readFileSync(join(root, p), 'utf8');

/** The nearest asmdef above a file (Unity's rule), or null (Assembly-CSharp). */
function asmdefOf(p) {
  let d = dirname(p);
  while (d.startsWith('client-unity/Assets')) {
    const out = execFileSync('git', ['ls-files', '--', `${d}/*.asmdef`], { cwd: root, encoding: 'utf8' }).trim().split('\n').filter((f) => f && dirname(f) === d);
    const local = out.length ? out : (existsSync(join(root, d)) ? execFileSync('ls', [join(root, d)], { encoding: 'utf8' }).split('\n').filter((f) => f.endsWith('.asmdef')).map((f) => `${d}/${f}`) : []);
    if (local.length) return local[0];
    d = dirname(d);
  }
  return null;
}
const constrained = (a) => {
  const j = JSON.parse(read(a));
  const editorOnly = Array.isArray(j.includePlatforms) && j.includePlatforms.length === 1 && j.includePlatforms[0] === 'Editor';
  const arena = (j.defineConstraints || []).some((c) => /FALLRUSH_ARENA/.test(c) && /UNITY_EDITOR\s*\|\|\s*FALLRUSH_ARENA|^FALLRUSH_ARENA$/.test(c.trim()));
  const tests = (j.defineConstraints || []).includes('UNITY_INCLUDE_TESTS') && editorOnly;
  return { editorOnly, arena, tests, name: j.name };
};

for (const [st, p] of rows) {
  if (st !== 'A') { bad.push(`${st} ${p}: W6 may only add files under client-unity`); continue; }
  if (p.startsWith('client-unity/ProjectSettings') || p.startsWith('client-unity/Packages')) { bad.push(`${p}: project settings / packages must not change`); continue; }
  if (p.endsWith('.meta')) {
    if (p.endsWith('.jslib.meta')) {
      const m = read(p);
      if (/defineConstraints:\s*\n\s*- FALLRUSH_ARENA/.test(m)) ok.push(`${p}: plugin limited to FALLRUSH_ARENA`); else bad.push(`${p}: jslib not constrained to FALLRUSH_ARENA`);
    }
    continue;
  }
  if (p.endsWith('.jslib')) { if (!rows.some(([s, q]) => s === 'A' && q === p + '.meta')) bad.push(`${p}: jslib without a committed .meta (would default to every WebGL build)`); continue; }
  if (p.endsWith('.cs') || p.endsWith('.asmdef')) {
    const a = p.endsWith('.asmdef') ? p : asmdefOf(p);
    if (!a) { bad.push(`${p}: no asmdef (would land in Assembly-CSharp, in every build)`); continue; }
    const c = constrained(a);
    if (c.editorOnly || c.arena) ok.push(`${p}: ${c.name} (${c.editorOnly ? 'editor only' : 'UNITY_EDITOR || FALLRUSH_ARENA'})`);
    else bad.push(`${p}: assembly ${c.name} is in player builds without FALLRUSH_ARENA`);
    continue;
  }
  if (p.endsWith('.unity')) {
    const scenes = read('client-unity/Assets/_Game/Editor/Build.cs');
    if (scenes.includes(p.split('/').pop().replace('.unity', ''))) bad.push(`${p}: referenced by Build.cs scene lists`); else ok.push(`${p}: not in the main build's scene list`);
    continue;
  }
  if (p.startsWith('client-unity/Assets/WebGLTemplates/ArenaSpectate/')) { ok.push(`${p}: template used only by ArenaBuild (main build's template unchanged in ProjectSettings)`); continue; }
  if (p.includes('/Resources/') || p.includes('/StreamingAssets/')) { bad.push(`${p}: Resources / StreamingAssets ship in every build`); continue; }
  ok.push(`${p}: asset (only in a build if a built scene or Resources references it)`);
}
// the main build's inputs: Build.cs and ProjectSettings must be byte-identical to base
for (const f of ['client-unity/Assets/_Game/Editor/Build.cs', 'client-unity/ProjectSettings/ProjectSettings.asset', 'client-unity/ProjectSettings/EditorBuildSettings.asset']) {
  const d = execFileSync('git', ['diff', `${base}...HEAD`, '--', f], { cwd: root, encoding: 'utf8' });
  if (d) bad.push(`${f}: changed`); else ok.push(`${f}: unchanged`);
}
// and the working tree must not carry an uncommitted change to them (e.g. a template left set after a failed build)
const dirty = execFileSync('git', ['status', '--porcelain', '--', 'client-unity/ProjectSettings', 'client-unity/Assets/_Game/Editor/Build.cs'], { cwd: root, encoding: 'utf8' }).trim();
if (dirty) bad.push(`working tree: ${dirty.replace(/\n/g, '; ')}`);

console.log(`W6 identity vs ${base}: ${rows.length} changed paths under client-unity`);
ok.forEach((l) => console.log('  ok   ' + l));
bad.forEach((l) => console.log('  FAIL ' + l));
console.log(bad.length ? `IDENTITY: FAIL (${bad.length})` : 'IDENTITY: OK (main WebGL build inputs unchanged; every W6 addition is editor-only or FALLRUSH_ARENA-only)');
process.exit(bad.length ? 1 : 0);
