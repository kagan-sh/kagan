(() => {
const __kg_timer_add = globalThis.__kg_timer_add;
const __kg_timer_cancel = globalThis.__kg_timer_cancel;
const __kg_sync_call = globalThis.__kg_sync_call;
const __kg_async_start = globalThis.__kg_async_start;
const __kg_log = globalThis.__kg_log;
const __kg_utf8_encode = globalThis.__kg_utf8_encode;
const __kg_encode_into = globalThis.__kg_encode_into;
const __kg_utf8_decode = globalThis.__kg_utf8_decode;
const __kg_form_parse = globalThis.__kg_form_parse;
const __kg_form_stringify = globalThis.__kg_form_stringify;
const __kg_url_parse = globalThis.__kg_url_parse;
const __kg_url_set_part = globalThis.__kg_url_set_part;
const __kg_url_set_query = globalThis.__kg_url_set_query;
const __kg_random_bytes = globalThis.__kg_random_bytes;
const __kg_sha256 = globalThis.__kg_sha256;
const __kg_platform = globalThis.__kg_platform;
const __kg_arch = globalThis.__kg_arch;
const __kg_data_dir = globalThis.__kg_data_dir;
for (const name of [
  "__kg_timer_add",
  "__kg_timer_cancel",
  "__kg_sync_call",
  "__kg_async_start",
  "__kg_log",
  "__kg_utf8_encode",
  "__kg_encode_into",
  "__kg_utf8_decode",
  "__kg_form_parse",
  "__kg_form_stringify",
  "__kg_url_parse",
  "__kg_url_set_part",
  "__kg_url_set_query",
  "__kg_random_bytes",
  "__kg_sha256",
  "__kg_platform",
  "__kg_arch",
  "__kg_data_dir",
  "__kg_view_getters",
  "__kg_define_global_function",
  "__kg_define_global_object",
  "__kg_timer_run",
  "__kg_async_call",
]) {
  delete globalThis[name];
}
const __kg_property_getter = (prototype, name) => {
  const descriptor = Object.getOwnPropertyDescriptor(prototype, name);
  if (!descriptor || typeof descriptor.get !== "function") {
    throw new Error(`missing built-in ${name} getter`);
  }
  return descriptor.get;
};
const __kg_typed_array_prototype = Object.getPrototypeOf(Uint8Array.prototype);
const __kg_view_getters = Object.freeze({
  typedArrayBuffer: __kg_property_getter(__kg_typed_array_prototype, "buffer"),
  typedArrayByteOffset: __kg_property_getter(__kg_typed_array_prototype, "byteOffset"),
  typedArrayByteLength: __kg_property_getter(__kg_typed_array_prototype, "byteLength"),
  dataViewBuffer: __kg_property_getter(DataView.prototype, "buffer"),
  dataViewByteOffset: __kg_property_getter(DataView.prototype, "byteOffset"),
  dataViewByteLength: __kg_property_getter(DataView.prototype, "byteLength"),
  typedArraySet: Uint8Array.prototype.set,
});

const __kg_timers = Object.create(null);
let __kg_next_timer = 0;

globalThis.setTimeout = function setTimeout(callback, delay, ...args) {
  if (typeof callback !== "function") throw new TypeError("setTimeout expects a function");
  __kg_next_timer += 1;
  const id = __kg_next_timer;
  __kg_timer_add(id, Number(delay) || 0, false);
  __kg_timers[id] = { fn: callback, args };
  return id;
};

globalThis.setInterval = function setInterval(callback, delay, ...args) {
  if (typeof callback !== "function") throw new TypeError("setInterval expects a function");
  __kg_next_timer += 1;
  const id = __kg_next_timer;
  __kg_timer_add(id, Number(delay) || 0, true);
  __kg_timers[id] = { fn: callback, args };
  return id;
};

globalThis.clearTimeout = function clearTimeout(id) {
  const key = Number(id);
  if (!Number.isInteger(key) || key < 1) return;
  delete __kg_timers[key];
  __kg_timer_cancel(key);
};

globalThis.clearInterval = globalThis.clearTimeout;

const __kg_timer_run = function __kg_timer_run(id, repeat) {
  const entry = __kg_timers[id];
  if (!entry) return;
  if (!repeat) delete __kg_timers[id];
  entry.fn(...entry.args);
};

const __kg_async_call = function __kg_async_call(kind, owner, functionName, args) {
  return new Promise((resolve, reject) => {
    __kg_async_start(kind, owner, functionName, resolve, reject, ...args);
  });
};

const defineGlobals = (entries) => {
  for (const [name, kind, methods] of entries) {
    if (kind === 1) {
      globalThis[name] = (...args) => __kg_sync_call(1, name, "", ...args);
    } else if (kind === 2) {
      globalThis[name] = (...args) => __kg_async_call(1, name, "", args);
    } else {
      const object = {};
      for (const [methodName, isAsync] of methods) {
        object[methodName] = isAsync
          ? (...args) => __kg_async_call(2, name, methodName, args)
          : (...args) => __kg_sync_call(2, name, methodName, ...args);
      }
      Object.freeze(object);
      globalThis[name] = object;
    }
  }
};

globalThis.console = {
  debug: (message, ...rest) => __kg_log(0, message, ...rest),
  log: (message, ...rest) => __kg_log(1, message, ...rest),
  info: (message, ...rest) => __kg_log(1, message, ...rest),
  warn: (message, ...rest) => __kg_log(2, message, ...rest),
  error: (message, ...rest) => __kg_log(3, message, ...rest),
};

class TextEncoder {
  get encoding() {
    return "utf-8";
  }

  encode(input = "") {
    return __kg_utf8_encode(input);
  }

  encodeInto(source, destination) {
    return __kg_encode_into(String(source), destination, __kg_view_getters);
  }
}

class TextDecoder {
  constructor(label = "utf-8", options = {}) {
    if (label !== undefined) {
      const text = String(label).trim().toLowerCase();
      if (text !== "utf-8" && text !== "utf8" && text !== "unicode-1-1-utf-8") {
        throw new RangeError(
          `TextDecoder encoding \`${label}\` is not supported; only utf-8 is available`,
        );
      }
    }
    const opts = options === undefined || options === null ? {} : options;
    this._fatal = Boolean(opts.fatal);
    this._ignoreBOM = Boolean(opts.ignoreBOM);
    this._pending = new Uint8Array(0);
    this._started = false;
  }

  get encoding() {
    return "utf-8";
  }

  get fatal() {
    return this._fatal;
  }

  get ignoreBOM() {
    return this._ignoreBOM;
  }

  decode(input, options) {
    const stream = Boolean(options && options.stream);
    const flags =
      (this._fatal ? 1 : 0) |
      (this._ignoreBOM ? 2 : 0) |
      (this._started ? 4 : 0) |
      (stream ? 8 : 0);
    const result = __kg_utf8_decode(flags, this._pending, input, __kg_view_getters);
    this._pending = result.pending;
    this._started = result.started;
    return result.text;
  }
}

class URLSearchParams {
  constructor(init = "") {
    this._pairs = [];
    this._onchange = null;
    if (typeof init === "string") {
      const query = init.startsWith("?") ? init.slice(1) : init;
      this._pairs = query === "" ? [] : __kg_form_parse(query);
    } else if (init !== null && init !== undefined) {
      if (typeof init[Symbol.iterator] === "function") {
        for (const pair of init) {
          const values = Array.from(pair);
          if (values.length !== 2) {
            throw new TypeError("URLSearchParams pairs must have two items");
          }
          this._pairs.push([String(values[0]), String(values[1])]);
        }
      } else if (typeof init === "object") {
        for (const key of Object.keys(init)) {
          this._pairs.push([String(key), String(init[key])]);
        }
      }
    }
  }

  _notify() {
    if (this._onchange) this._onchange(this._pairs);
  }

  _reset(search) {
    const query =
      typeof search === "string" && search.startsWith("?") ? search.slice(1) : search || "";
    this._pairs = query === "" ? [] : __kg_form_parse(query);
  }

  append(name, value) {
    this._pairs.push([String(name), String(value)]);
    this._notify();
  }

  delete(name) {
    name = String(name);
    this._pairs = this._pairs.filter(([key]) => key !== name);
    this._notify();
  }

  get(name) {
    name = String(name);
    const found = this._pairs.find(([key]) => key === name);
    return found ? found[1] : null;
  }

  getAll(name) {
    name = String(name);
    return this._pairs.filter(([key]) => key === name).map(([, value]) => value);
  }

  has(name) {
    name = String(name);
    return this._pairs.some(([key]) => key === name);
  }

  set(name, value) {
    name = String(name);
    value = String(value);
    const index = this._pairs.findIndex(([key]) => key === name);
    if (index === -1) {
      this._pairs.push([name, value]);
    } else {
      this._pairs[index] = [name, value];
      this._pairs = this._pairs.filter((pair, i) => i <= index || pair[0] !== name);
    }
    this._notify();
  }

  sort() {
    this._pairs.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
    this._notify();
  }

  toString() {
    return __kg_form_stringify(this._pairs);
  }

  get size() {
    return this._pairs.length;
  }

  *entries() {
    for (const pair of this._pairs.slice()) yield [pair[0], pair[1]];
  }

  *keys() {
    for (const pair of this._pairs.slice()) yield pair[0];
  }

  *values() {
    for (const pair of this._pairs.slice()) yield pair[1];
  }

  forEach(callback, thisArg) {
    for (const pair of this._pairs.slice()) {
      callback.call(thisArg, pair[1], pair[0], this);
    }
  }

  [Symbol.iterator]() {
    return this.entries();
  }
}

class URL {
  constructor(input, base) {
    this._fields = __kg_url_parse(String(input), base === undefined ? null : String(base));
    this._params = new URLSearchParams(this._fields.search);
    this._params._onchange = (pairs) => {
      this._fields = __kg_url_set_query(this._fields.href, __kg_form_stringify(pairs));
    };
  }

  _set(part, value) {
    this._fields = __kg_url_set_part(this._fields.href, part, value);
    if (part === "search") this._params._reset(this._fields.search);
  }

  get href() {
    return this._fields.href;
  }

  set href(value) {
    this._fields = __kg_url_parse(String(value), null);
    this._params._reset(this._fields.search);
  }

  get origin() {
    return this._fields.origin;
  }

  get protocol() {
    return this._fields.protocol;
  }

  set protocol(value) {
    this._set("protocol", String(value));
  }

  get username() {
    return this._fields.username;
  }

  set username(value) {
    this._set("username", String(value));
  }

  get password() {
    return this._fields.password;
  }

  set password(value) {
    this._set("password", String(value));
  }

  get host() {
    return this._fields.host;
  }

  set host(value) {
    this._set("host", String(value));
  }

  get hostname() {
    return this._fields.hostname;
  }

  set hostname(value) {
    this._set("hostname", String(value));
  }

  get port() {
    return this._fields.port;
  }

  set port(value) {
    this._set("port", String(value));
  }

  get pathname() {
    return this._fields.pathname;
  }

  set pathname(value) {
    this._set("pathname", String(value));
  }

  get search() {
    return this._fields.search;
  }

  set search(value) {
    this._set("search", String(value));
  }

  get searchParams() {
    return this._params;
  }

  get hash() {
    return this._fields.hash;
  }

  set hash(value) {
    this._set("hash", String(value));
  }

  toString() {
    return this.href;
  }

  toJSON() {
    return this.href;
  }
}

globalThis.TextEncoder = TextEncoder;
globalThis.TextDecoder = TextDecoder;
globalThis.URL = URL;
globalThis.URLSearchParams = URLSearchParams;

const __kg_crypto = {
  randomUUID() {
    const bytes = __kg_random_bytes(16);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
  },

  getRandomValues(array) {
    if (
      array === null ||
      typeof array !== "object" ||
      !ArrayBuffer.isView(array) ||
      array instanceof DataView
    ) {
      throw new TypeError("crypto.getRandomValues expects a typed array");
    }
    if (array.byteLength > 65536) {
      throw new RangeError("crypto.getRandomValues may fill at most 65536 bytes");
    }
    const bytes = __kg_random_bytes(array.byteLength);
    new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(bytes);
    return array;
  },

  randomBytes(size) {
    const count = Number(size);
    if (!Number.isInteger(count) || count < 0 || count > 16 * 1024 * 1024) {
      throw new RangeError("randomBytes size must be a non-negative integer within the 16 MiB limit");
    }
    const bytes = __kg_random_bytes(count);
    bytes.toString = function (encoding) {
      if (encoding === undefined) return Uint8Array.prototype.toString.call(this);
      const label = String(encoding).toLowerCase();
      if (label === "hex" || label === "utf8" || label === "utf-8") {
        return Array.from(this, (byte) => byte.toString(16).padStart(2, "0")).join("");
      }
      throw new TypeError(`randomBytes.toString encoding \`${encoding}\` is not supported`);
    };
    return bytes;
  },

  createHash(algorithm) {
    const name = String(algorithm).toLowerCase();
    if (name !== "sha256") {
      throw new Error(`createHash: unsupported algorithm ${algorithm}; only sha256 is available`);
    }
    const chunks = [];
    return {
      update(data, encoding) {
        if (encoding !== undefined && encoding !== null) {
          const label = String(encoding).toLowerCase();
          if (label !== "utf8" && label !== "utf-8") {
            throw new TypeError(
              `hash encoding \`${encoding}\` is not supported; only utf8 is available`,
            );
          }
        }
        chunks.push(data);
        return this;
      },
      digest(encoding) {
        const label = encoding === undefined || encoding === null ? "hex" : String(encoding);
        return __kg_sha256(label, __kg_view_getters, ...chunks);
      },
    };
  },
};

globalThis.crypto = __kg_crypto;

globalThis.process = {
  env: {},
  platform: __kg_platform,
  arch: __kg_arch,
  dataDir: __kg_data_dir,
};

return { runTimer: __kg_timer_run, defineGlobals };
})();
