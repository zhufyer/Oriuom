// Alnilam DOM prelude: builds the Web-facing objects on top of the native `__d_*` primitives.
(function (g) {
  "use strict";
  const cache = new Map();
  const ids = (s) => (s === "" ? [] : s.split(",").map(Number));
  const wrap = (id) => {
    if (id === undefined || id === null || id < 0) return null;
    let n = cache.get(id);
    if (n) return n;
    const k = __d_kind(id);
    n = k === 1 ? new Element(id) : k === 3 ? new Text(id) : k === 8 ? new Comment(id) : k === 9 ? new HTMLDocument(id) : new Node(id);
    cache.set(id, n);
    return n;
  };
  const toNode = (x) => (x instanceof Node ? x : wrap(__d_create_text(String(x))));
  const kebab = (p) => (p.startsWith("--") ? p : p.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase()).replace(/^webkit-/, "-webkit-"));
  const camel = (p) => p.replace(/-([a-z])/g, (_, c) => c.toUpperCase());

  // ------------------------------------------------------------------ events
  class Event {
    constructor(type, init = {}) {
      this.type = String(type);
      this.bubbles = !!init.bubbles;
      this.cancelable = !!init.cancelable;
      this.composed = !!init.composed;
      this.detail = init.detail === undefined ? null : init.detail;
      this.target = null;
      this.currentTarget = null;
      this.eventPhase = 0;
      this.defaultPrevented = false;
      this.timeStamp = now;
      this.isTrusted = false;
      this._stop = false;
      this._stopNow = false;
    }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    stopPropagation() { this._stop = true; }
    stopImmediatePropagation() { this._stop = true; this._stopNow = true; }
    composedPath() { return this._path ? this._path.slice() : []; }
  }
  class CustomEvent extends Event {}
  class UIEvent extends Event {}
  class MouseEvent extends UIEvent {
    constructor(t, i = {}) { super(t, i); this.clientX = i.clientX || 0; this.clientY = i.clientY || 0; this.button = i.button || 0; }
  }
  class KeyboardEvent extends UIEvent {
    constructor(t, i = {}) { super(t, i); this.key = i.key || ""; this.code = i.code || ""; }
  }

  const listeners = new WeakMap();
  class EventTarget {
    addEventListener(type, cb, opts) {
      if (!cb) return;
      const capture = typeof opts === "boolean" ? opts : !!(opts && opts.capture);
      const once = !!(opts && typeof opts === "object" && opts.once);
      let m = listeners.get(this);
      if (!m) listeners.set(this, (m = new Map()));
      const list = m.get(type) || [];
      if (!list.some((l) => l.cb === cb && l.capture === capture)) list.push({ cb, capture, once });
      m.set(type, list);
    }
    removeEventListener(type, cb, opts) {
      const capture = typeof opts === "boolean" ? opts : !!(opts && opts.capture);
      const m = listeners.get(this);
      if (!m || !m.has(type)) return;
      m.set(type, m.get(type).filter((l) => !(l.cb === cb && l.capture === capture)));
    }
    _invoke(ev, phase) {
      const m = listeners.get(this);
      ev.currentTarget = this;
      const list = (m && m.get(ev.type)) || [];
      for (const l of list.slice()) {
        if (phase === 1 && !l.capture) continue;
        if (phase === 3 && l.capture) continue;
        if (l.once) this.removeEventListener(ev.type, l.cb, l.capture);
        try {
          if (typeof l.cb === "function") l.cb.call(this, ev);
          else if (l.cb && typeof l.cb.handleEvent === "function") l.cb.handleEvent(ev);
        } catch (e) { reportError(e); }
        if (ev._stopNow) break;
      }
      const h = this["on" + ev.type];
      if (phase !== 1 && typeof h === "function") {
        try { if (h.call(this, ev) === false) ev.preventDefault(); } catch (e) { reportError(e); }
      }
    }
    dispatchEvent(ev) {
      ev.target = this;
      const path = [];
      for (let n = this.parentNode; n; n = n.parentNode) path.push(n);
      if (this instanceof Node && path.length && path[path.length - 1] instanceof HTMLDocument) path.push(g);
      ev._path = [this, ...path];
      for (let i = path.length - 1; i >= 0 && !ev._stop; i--) { ev.eventPhase = 1; path[i]._invoke(ev, 1); }
      if (!ev._stop) { ev.eventPhase = 2; this._invoke(ev, 2); }
      if (ev.bubbles) for (let i = 0; i < path.length && !ev._stop; i++) { ev.eventPhase = 3; path[i]._invoke(ev, 3); }
      ev.eventPhase = 0;
      ev.currentTarget = null;
      return !ev.defaultPrevented;
    }
  }

  // ------------------------------------------------------------------ nodes
  class Node extends EventTarget {
    constructor(id) { super(); Object.defineProperty(this, "__id", { value: id }); }
    get nodeType() { return __d_kind(this.__id); }
    get nodeName() { return "#node"; }
    get ownerDocument() { return this.nodeType === 9 ? null : document; }
    get parentNode() { return wrap(__d_parent(this.__id)); }
    get parentElement() { const p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    get childNodes() { return ids(__d_children(this.__id)).map(wrap); }
    get firstChild() { return this.childNodes[0] || null; }
    get lastChild() { const c = this.childNodes; return c[c.length - 1] || null; }
    _sib(d) { const p = this.parentNode; if (!p) return null; const c = p.childNodes; return c[c.indexOf(this) + d] || null; }
    get nextSibling() { return this._sib(1); }
    get previousSibling() { return this._sib(-1); }
    get isConnected() { for (let n = this; n; n = n.parentNode) if (n.nodeType === 9) return true; return false; }
    get textContent() { return __d_text(this.__id); }
    set textContent(v) { __d_set_text(this.__id, v === null ? "" : String(v)); }
    get nodeValue() { return null; }
    hasChildNodes() { return this.childNodes.length > 0; }
    _adopt(c) {
      if (c instanceof DocumentFragment) { for (const k of c.childNodes) this._adopt(k); return []; }
      return [c];
    }
    insertBefore(c, ref) {
      if (c instanceof DocumentFragment) { for (const k of c.childNodes) this.insertBefore(k, ref); return c; }
      if (!__d_insert(this.__id, c.__id, ref ? ref.__id : -1)) throw new DOMException("HierarchyRequestError");
      return c;
    }
    appendChild(c) { return this.insertBefore(c, null); }
    removeChild(c) { if (c.parentNode !== this) throw new DOMException("NotFoundError"); __d_remove(c.__id); return c; }
    replaceChild(n, o) { this.insertBefore(n, o); this.removeChild(o); return o; }
    cloneNode(deep) { return wrap(__d_clone(this.__id, !!deep)); }
    contains(o) { for (let n = o; n; n = n.parentNode) if (n === this) return true; return false; }
    isSameNode(o) { return o === this; }
    getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; }
  }
  const ParentNode = {
    get children() { return this.childNodes.filter((n) => n.nodeType === 1); },
    get childElementCount() { return this.children.length; },
    get firstElementChild() { return this.children[0] || null; },
    get lastElementChild() { const c = this.children; return c[c.length - 1] || null; },
    querySelector(sel) { const r = __d_query(this.__id, String(sel), false); return r === "" ? null : wrap(Number(r)); },
    querySelectorAll(sel) { return ids(__d_query(this.__id, String(sel), true)).map(wrap); },
    getElementsByTagName(t) { return t === "*" ? this.querySelectorAll("*") : this.querySelectorAll(String(t)); },
    getElementsByClassName(c) { const s = String(c).trim(); return s ? this.querySelectorAll(s.split(/\s+/).map((x) => "." + CSS.escape(x)).join("")) : []; },
    append(...ns) { for (const n of ns) this.appendChild(toNode(n)); },
    prepend(...ns) { const f = this.firstChild; for (const n of ns) this.insertBefore(toNode(n), f); },
    replaceChildren(...ns) { for (const c of this.childNodes) __d_remove(c.__id); this.append(...ns); },
  };
  const ChildNode = {
    remove() { __d_remove(this.__id); },
    before(...ns) { const p = this.parentNode; if (p) for (const n of ns) p.insertBefore(toNode(n), this); },
    after(...ns) { const p = this.parentNode; if (!p) return; const nx = this.nextSibling; for (const n of ns) p.insertBefore(toNode(n), nx); },
    replaceWith(...ns) { const p = this.parentNode; if (!p) return; this.before(...ns); p.removeChild(this); },
    get nextElementSibling() { let n = this.nextSibling; while (n && n.nodeType !== 1) n = n.nextSibling; return n; },
    get previousElementSibling() { let n = this.previousSibling; while (n && n.nodeType !== 1) n = n.previousSibling; return n; },
  };
  const mixin = (C, M) => Object.defineProperties(C.prototype, Object.getOwnPropertyDescriptors(M));

  class CharacterData extends Node {
    get data() { return __d_data(this.__id); }
    set data(v) { __d_set_data(this.__id, String(v)); }
    get nodeValue() { return this.data; }
    set nodeValue(v) { this.data = v; }
    get length() { return this.data.length; }
    appendData(s) { this.data += s; }
  }
  class Text extends CharacterData {
    get nodeName() { return "#text"; }
    get wholeText() { return this.data; }
  }
  class Comment extends CharacterData {
    get nodeName() { return "#comment"; }
  }
  mixin(CharacterData, ChildNode);

  class DOMTokenList {
    constructor(el, attr) { this._el = el; this._a = attr; }
    _get() { return (this._el.getAttribute(this._a) || "").split(/\s+/).filter(Boolean); }
    _set(l) { this._el.setAttribute(this._a, l.join(" ")); }
    get length() { return this._get().length; }
    get value() { return this._get().join(" "); }
    item(i) { return this._get()[i] ?? null; }
    contains(t) { return this._get().includes(t); }
    add(...t) { const l = this._get(); for (const x of t) if (!l.includes(x)) l.push(x); this._set(l); }
    remove(...t) { this._set(this._get().filter((x) => !t.includes(x))); }
    toggle(t, force) {
      const has = this.contains(t);
      const want = force === undefined ? !has : !!force;
      if (want && !has) this.add(t);
      if (!want && has) this.remove(t);
      return want;
    }
    replace(a, b) { const l = this._get(); const i = l.indexOf(a); if (i < 0) return false; l[i] = b; this._set(l); return true; }
    forEach(f, t) { this._get().forEach(f, t); }
    [Symbol.iterator]() { return this._get()[Symbol.iterator](); }
    toString() { return this.value; }
  }

  const parseStyle = (s) => {
    const m = new Map();
    for (const decl of (s || "").split(";")) {
      const i = decl.indexOf(":");
      if (i > 0) m.set(decl.slice(0, i).trim().toLowerCase(), decl.slice(i + 1).trim());
    }
    return m;
  };
  const styleFor = (el) => {
    const read = () => parseStyle(el.getAttribute("style"));
    const write = (m) => {
      const s = [...m].filter(([, v]) => v !== "").map(([k, v]) => `${k}: ${v};`).join(" ");
      if (s) el.setAttribute("style", s); else el.removeAttribute("style");
    };
    const api = {
      getPropertyValue: (p) => read().get(p.toLowerCase()) || "",
      setProperty: (p, v, prio) => { const m = read(); const k = p.startsWith("--") ? p : p.toLowerCase(); if (v === null || v === "") m.delete(k); else m.set(k, String(v) + (prio === "important" ? " !important" : "")); write(m); },
      removeProperty: (p) => { const m = read(); const k = p.toLowerCase(); const old = m.get(k) || ""; m.delete(k); write(m); return old; },
    };
    return new Proxy(api, {
      get(t, p) {
        if (typeof p !== "string") return undefined;
        if (p in t) return t[p];
        if (p === "cssText") return el.getAttribute("style") || "";
        if (p === "length") return read().size;
        return read().get(kebab(p)) || "";
      },
      set(t, p, v) {
        if (p === "cssText") { el.setAttribute("style", String(v)); return true; }
        t.setProperty(kebab(String(p)), v === null ? "" : String(v));
        return true;
      },
    });
  };
  const datasetFor = (el) =>
    new Proxy({}, {
      get: (_, p) => (typeof p === "string" ? el.getAttribute("data-" + kebab(p)) ?? undefined : undefined),
      set: (_, p, v) => { el.setAttribute("data-" + kebab(String(p)), String(v)); return true; },
      deleteProperty: (_, p) => { el.removeAttribute("data-" + kebab(String(p))); return true; },
      has: (_, p) => el.hasAttribute("data-" + kebab(String(p))),
      ownKeys: () => el.getAttributeNames().filter((n) => n.startsWith("data-")).map((n) => camel(n.slice(5))),
      getOwnPropertyDescriptor: (_, p) => {
        const v = el.getAttribute("data-" + kebab(String(p)));
        return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true };
      },
    });

  const BOOL_PROPS = ["hidden", "disabled", "checked", "selected", "required", "readOnly", "multiple", "open", "autofocus"];
  const STR_PROPS = ["title", "lang", "dir", "href", "src", "alt", "name", "type", "placeholder", "rel", "target", "action", "method", "role", "width", "height", "colSpan", "rowSpan", "htmlFor", "tabIndex"];
  const attrName = (p) => ({ htmlFor: "for", readOnly: "readonly", colSpan: "colspan", rowSpan: "rowspan", tabIndex: "tabindex" })[p] || p.toLowerCase();

  class Element extends Node {
    get nodeName() { return this.tagName; }
    get tagName() { return __d_tag(this.__id).toUpperCase(); }
    get localName() { return __d_tag(this.__id); }
    get namespaceURI() { return "http://www.w3.org/1999/xhtml"; }
    get id() { return this.getAttribute("id") || ""; }
    set id(v) { this.setAttribute("id", v); }
    get className() { return this.getAttribute("class") || ""; }
    set className(v) { this.setAttribute("class", v); }
    get classList() { return this._cl || (this._cl = new DOMTokenList(this, "class")); }
    get style() { return this._st || (this._st = styleFor(this)); }
    get dataset() { return this._ds || (this._ds = datasetFor(this)); }
    getAttribute(n) { return __d_attr(this.__id, String(n)); }
    setAttribute(n, v) { __d_set_attr(this.__id, String(n), String(v)); }
    removeAttribute(n) { __d_rm_attr(this.__id, String(n)); }
    hasAttribute(n) { return this.getAttribute(n) !== null; }
    toggleAttribute(n, force) {
      const want = force === undefined ? !this.hasAttribute(n) : !!force;
      if (want) this.setAttribute(n, ""); else this.removeAttribute(n);
      return want;
    }
    getAttributeNames() { return this._attrs().map(([k]) => k); }
    hasAttributes() { return this._attrs().length > 0; }
    _attrs() { const s = __d_attrs(this.__id); return s === "" ? [] : s.split("\u0002").map((p) => p.split("\u0001")); }
    get attributes() { return this._attrs().map(([name, value]) => ({ name, value, localName: name })); }
    get innerHTML() { return __d_html(this.__id, false); }
    set innerHTML(v) { __d_set_html(this.__id, String(v)); }
    get outerHTML() { return __d_html(this.__id, true); }
    set outerHTML(v) {
      const p = this.parentNode;
      if (!p) return;
      const t = document.createElement("template-holder");
      t.innerHTML = String(v);
      for (const k of t.childNodes) p.insertBefore(k, this);
      p.removeChild(this);
    }
    get innerText() { return this.textContent; }
    set innerText(v) { this.textContent = v; }
    insertAdjacentHTML(pos, html) {
      const t = document.createElement("template-holder");
      t.innerHTML = String(html);
      this._insertAdj(pos, t.childNodes);
    }
    insertAdjacentElement(pos, el) { this._insertAdj(pos, [el]); return el; }
    insertAdjacentText(pos, s) { this._insertAdj(pos, [document.createTextNode(s)]); }
    _insertAdj(pos, nodes) {
      switch (String(pos).toLowerCase()) {
        case "beforebegin": for (const n of nodes) this.parentNode && this.parentNode.insertBefore(n, this); break;
        case "afterbegin": { const f = this.firstChild; for (const n of nodes) this.insertBefore(n, f); break; }
        case "beforeend": for (const n of nodes) this.appendChild(n); break;
        case "afterend": { const p = this.parentNode, nx = this.nextSibling; if (p) for (const n of nodes) p.insertBefore(n, nx); break; }
        default: throw new DOMException("SyntaxError");
      }
    }
    matches(sel) { return __d_matches(this.__id, String(sel)); }
    closest(sel) { for (let n = this; n && n.nodeType === 1; n = n.parentNode) if (n.matches(sel)) return n; return null; }
    click() { this.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })); }
    focus() { document.activeElement = this; this.dispatchEvent(new Event("focus")); }
    blur() { if (document.activeElement === this) document.activeElement = document.body; this.dispatchEvent(new Event("blur")); }
    getBoundingClientRect() { return { x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0 }; }
    getClientRects() { return []; }
    scrollIntoView() {}
    get value() { return this.localName === "textarea" ? this.textContent : this.getAttribute("value") ?? ""; }
    set value(v) { if (this.localName === "textarea") this.textContent = v; else this.setAttribute("value", v); }
    get content() { if (this.localName !== "template") return undefined; const f = document.createDocumentFragment(); for (const k of this.childNodes) f.appendChild(k.cloneNode(true)); return f; }
  }
  for (const p of BOOL_PROPS) Object.defineProperty(Element.prototype, p, { get() { return this.hasAttribute(attrName(p)); }, set(v) { this.toggleAttribute(attrName(p), !!v); }, configurable: true });
  for (const p of STR_PROPS) Object.defineProperty(Element.prototype, p, { get() { return this.getAttribute(attrName(p)) ?? ""; }, set(v) { this.setAttribute(attrName(p), v); }, configurable: true });
  mixin(Element, ParentNode);
  mixin(Element, ChildNode);
  class HTMLElement extends Element {}

  class DocumentFragment extends Node {
    get nodeName() { return "#document-fragment"; }
    get nodeType() { return 11; }
  }
  mixin(DocumentFragment, ParentNode);

  class HTMLDocument extends Node {
    get nodeName() { return "#document"; }
    get documentElement() { return this.children[0] || null; }
    get head() { return this.querySelector("head"); }
    get body() { return this.querySelector("body"); }
    get title() { const t = this.querySelector("title"); return t ? t.textContent.trim().replace(/\s+/g, " ") : ""; }
    set title(v) { let t = this.querySelector("title"); if (!t && this.head) { t = this.createElement("title"); this.head.appendChild(t); } if (t) t.textContent = v; }
    get readyState() { return readyState; }
    get defaultView() { return g; }
    get compatMode() { return "CSS1Compat"; }
    get characterSet() { return "UTF-8"; }
    get forms() { return this.querySelectorAll("form"); }
    get images() { return this.querySelectorAll("img"); }
    get links() { return this.querySelectorAll("a[href], area[href]"); }
    get scripts() { return this.querySelectorAll("script"); }
    getElementById(id) { return this.querySelector("#" + CSS.escape(String(id))); }
    createElement(t) { return wrap(__d_create(String(t))); }
    createElementNS(_, t) { return this.createElement(t); }
    createTextNode(s) { return wrap(__d_create_text(String(s))); }
    createComment(s) { return wrap(__d_create_comment(String(s))); }
    createDocumentFragment() {
      const holder = __d_create("#fragment");
      const f = new DocumentFragment(holder);
      cache.set(holder, f);
      return f;
    }
    createEvent() { return new Event(""); }
  }
  mixin(HTMLDocument, ParentNode);

  class DOMException extends Error {
    constructor(name, message) { super(message || name); this.name = name; }
  }

  // ------------------------------------------------------------------ globals
  const fmt = (v) => {
    if (typeof v === "string") return v;
    if (v instanceof Node) return v.nodeType === 1 ? `<${v.localName}>` : v.nodeName;
    if (v instanceof Error) return `${v.name}: ${v.message}`;
    if (typeof v === "object" && v !== null) { try { return JSON.stringify(v); } catch (_) { return String(v); } }
    return String(v);
  };
  const out = (level) => (...a) => __console(level, a.map(fmt).join(" "));
  const console = { log: out("log"), info: out("info"), debug: out("debug"), warn: out("warn"), error: out("error"), trace: out("trace"), assert: (c, ...a) => { if (!c) out("error")("Assertion failed:", ...a); }, table: out("log"), group: () => {}, groupEnd: () => {}, time: () => {}, timeEnd: () => {} };
  function reportError(e) { console.error(e && e.stack ? e.stack : e); }

  // Virtual-time event loop: tasks run in (time, sequence) order after the scripts.
  let now = 0, seq = 0, readyState = "loading";
  const tasks = new Map();
  const schedule = (fn, delay, args, repeat) => {
    const id = ++seq;
    delay = Math.max(0, Number(delay) || 0);
    tasks.set(id, { at: now + delay, seq: id, fn, args, repeat: repeat ? Math.max(1, delay) : 0 });
    return id;
  };
  g.__runTask = () => {
    let best = null;
    for (const t of tasks.values()) if (!best || t.at < best.at || (t.at === best.at && t.seq < best.seq)) best = t;
    if (!best) return false;
    now = Math.max(now, best.at);
    const key = [...tasks].find(([, t]) => t === best)[0];
    if (best.repeat) { best.at = now + best.repeat; best.seq = ++seq; } else tasks.delete(key);
    if (typeof best.fn === "function") best.fn(...best.args);
    return true;
  };

  const document = wrap(0);
  const win = g;
  const storage = () => {
    const m = new Map();
    return { getItem: (k) => (m.has(String(k)) ? m.get(String(k)) : null), setItem: (k, v) => m.set(String(k), String(v)), removeItem: (k) => m.delete(String(k)), clear: () => m.clear(), key: (i) => [...m.keys()][i] ?? null, get length() { return m.size; } };
  };
  const CSS = { escape: (s) => String(s).replace(/([^\w-])/g, "\\$1").replace(/^(\d)/, "\\3$1 "), supports: () => true };
  Object.assign(g, {
    window: win, self: win, globalThis: win, document, console, Event, CustomEvent, UIEvent, MouseEvent, KeyboardEvent, EventTarget,
    Node, Element, HTMLElement, Text, Comment, CharacterData, DocumentFragment, HTMLDocument, Document: HTMLDocument, DOMException, DOMTokenList, CSS,
    setTimeout: (fn, d, ...a) => schedule(fn, d, a, false),
    setInterval: (fn, d, ...a) => schedule(fn, d, a, true),
    clearTimeout: (id) => tasks.delete(id),
    clearInterval: (id) => tasks.delete(id),
    requestAnimationFrame: (fn) => schedule(() => fn(now), 16, [], false),
    cancelAnimationFrame: (id) => tasks.delete(id),
    queueMicrotask: (fn) => Promise.resolve().then(fn),
    reportError,
    performance: { now: () => now, timeOrigin: 0, mark() {}, measure() {} },
    navigator: { userAgent: "Mozilla/5.0 (X11; Linux) Alnilam/0.6 Oriuom/0.6", language: "fa-IR", languages: ["fa-IR", "en"], onLine: true, cookieEnabled: false, platform: "Linux" },
    location: { href: "about:blank", protocol: "about:", host: "", hostname: "", pathname: "blank", search: "", hash: "", origin: "null", reload() {}, assign() {}, replace() {} },
    localStorage: storage(), sessionStorage: storage(),
    innerWidth: 960, innerHeight: 768, devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0,
    scrollTo() {}, scrollBy() {}, alert() {}, confirm: () => false, prompt: () => null,
    matchMedia: (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }),
    getComputedStyle: (el) => el.style,
  });
  for (const k of ["addEventListener", "removeEventListener", "dispatchEvent", "_invoke"]) g[k] = EventTarget.prototype[k];
  g.__fireReady = () => { readyState = "interactive"; document.dispatchEvent(new Event("DOMContentLoaded", { bubbles: true })); };
  g.__fireLoad = () => { readyState = "complete"; win.dispatchEvent(new Event("load")); };
})(globalThis);
