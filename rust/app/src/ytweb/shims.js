// Sustitutos de los módulos de Node que importa src/yt.js (ADR-030). Se sirven por separado:
// /shim/vm.js y /shim/i18n.js (el import map de yt.html los pone en lugar de node:vm e i18n.js).
//@@vm
// node:vm en el navegador: runInNewContext(código, globales) evalúa el código con esos nombres.
// (Sin límite de tiempo: no hay forma de cortar un Function a los 5 s.)
export default {
  runInNewContext(code, sandbox = {}) {
    const keys = Object.keys(sandbox);
    return new Function(...keys, `return ${code}`)(...keys.map((k) => sandbox[k]));
  },
};
//@@i18n
// tr() de src/i18n.js con el mismo diccionario; el idioma lo pone Rust (window.__ytLang).
import EN from '/renderer/i18n/en.js';
const DICTS = { en: EN };
export function tr(s, vars) {
  const lang = window.__ytLang || 'es';
  let out = (lang !== 'es' && DICTS[lang]?.[s]) || s;
  if (vars) out = out.replace(/\{(\w+)\}/g, (m, k) => (k in vars ? String(vars[k]) : m));
  return out;
}
