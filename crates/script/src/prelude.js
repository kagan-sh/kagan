(() => {
const kg_timer_add = globalThis.__kg_timer_add;
const kg_timer_cancel = globalThis.__kg_timer_cancel;
const kg_sync_call = globalThis.__kg_sync_call;
const kg_async_start = globalThis.__kg_async_start;
const kg_log = globalThis.__kg_log;
const kg_utf8_encode = globalThis.__kg_utf8_encode;
const kg_encode_into = globalThis.__kg_encode_into;
const kg_utf8_decode = globalThis.__kg_utf8_decode;
const kg_random_bytes = globalThis.__kg_random_bytes;
const kg_sha256 = globalThis.__kg_sha256;
const kg_platform = globalThis.__kg_platform;
const kg_arch = globalThis.__kg_arch;
const kg_data_dir = globalThis.__kg_data_dir;
for (const name of [
  "__kg_timer_add",
  "__kg_timer_cancel",
  "__kg_sync_call",
  "__kg_async_start",
  "__kg_log",
  "__kg_utf8_encode",
  "__kg_encode_into",
  "__kg_utf8_decode",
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
const kg_property_getter = (prototype, name) => {
  const descriptor = Object.getOwnPropertyDescriptor(prototype, name);
  if (!descriptor || typeof descriptor.get !== "function") {
    throw new Error(`missing built-in ${name} getter`);
  }
  return descriptor.get;
};
const kg_typed_array_prototype = Object.getPrototypeOf(Uint8Array.prototype);
const kg_view_getters = Object.freeze({
  typedArrayBuffer: kg_property_getter(kg_typed_array_prototype, "buffer"),
  typedArrayByteOffset: kg_property_getter(kg_typed_array_prototype, "byteOffset"),
  typedArrayByteLength: kg_property_getter(kg_typed_array_prototype, "byteLength"),
  dataViewBuffer: kg_property_getter(DataView.prototype, "buffer"),
  dataViewByteOffset: kg_property_getter(DataView.prototype, "byteOffset"),
  dataViewByteLength: kg_property_getter(DataView.prototype, "byteLength"),
  typedArraySet: Uint8Array.prototype.set,
});

const kg_timers = Object.create(null);
let kg_next_timer = 0;

globalThis.setTimeout = function setTimeout(callback, delay, ...args) {
  if (typeof callback !== "function") throw new TypeError("setTimeout expects a function");
  kg_next_timer += 1;
  const id = kg_next_timer;
  kg_timer_add(id, Number(delay) || 0, false);
  kg_timers[id] = { fn: callback, args };
  return id;
};

globalThis.setInterval = function setInterval(callback, delay, ...args) {
  if (typeof callback !== "function") throw new TypeError("setInterval expects a function");
  kg_next_timer += 1;
  const id = kg_next_timer;
  kg_timer_add(id, Number(delay) || 0, true);
  kg_timers[id] = { fn: callback, args };
  return id;
};

globalThis.clearTimeout = function clearTimeout(id) {
  const key = Number(id);
  if (!Number.isInteger(key) || key < 1) return;
  delete kg_timers[key];
  kg_timer_cancel(key);
};

globalThis.clearInterval = globalThis.clearTimeout;

const kg_timer_run = function kg_timer_run(id, repeat) {
  const entry = kg_timers[id];
  if (!entry) return;
  if (!repeat) delete kg_timers[id];
  entry.fn(...entry.args);
};

const kg_async_call = function kg_async_call(kind, owner, functionName, args) {
  return new Promise((resolve, reject) => {
    kg_async_start(kind, owner, functionName, resolve, reject, ...args);
  });
};

const defineGlobals = (entries) => {
  for (const [name, kind, methods] of entries) {
    if (kind === 1) {
      globalThis[name] = (...args) => kg_sync_call(1, name, "", ...args);
    } else if (kind === 2) {
      globalThis[name] = (...args) => kg_async_call(1, name, "", args);
    } else {
      const object = {};
      for (const [methodName, isAsync] of methods) {
        object[methodName] = isAsync
          ? (...args) => kg_async_call(2, name, methodName, args)
          : (...args) => kg_sync_call(2, name, methodName, ...args);
      }
      Object.freeze(object);
      globalThis[name] = object;
    }
  }
};

globalThis.console = {
  debug: (message, ...rest) => kg_log(0, message, ...rest),
  log: (message, ...rest) => kg_log(1, message, ...rest),
  info: (message, ...rest) => kg_log(1, message, ...rest),
  warn: (message, ...rest) => kg_log(2, message, ...rest),
  error: (message, ...rest) => kg_log(3, message, ...rest),
};

class TextEncoder {
  get encoding() {
    return "utf-8";
  }

  encode(input = "") {
    return kg_utf8_encode(input);
  }

  encodeInto(source, destination) {
    return kg_encode_into(String(source), destination, kg_view_getters);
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

  decode(input) {
    const flags = (this._fatal ? 1 : 0) | (this._ignoreBOM ? 2 : 0);
    return kg_utf8_decode(flags, input, kg_view_getters);
  }
}

globalThis.TextEncoder = TextEncoder;
globalThis.TextDecoder = TextDecoder;

const kg_crypto = {
  randomUUID() {
    const bytes = kg_random_bytes(16);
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
    const bytes = kg_random_bytes(array.byteLength);
    new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(bytes);
    return array;
  },

  randomBytes(size) {
    const count = Number(size);
    if (!Number.isInteger(count) || count < 0 || count > 16 * 1024 * 1024) {
      throw new RangeError("randomBytes size must be a non-negative integer within the 16 MiB limit");
    }
    const bytes = kg_random_bytes(count);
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
        return kg_sha256(label, kg_view_getters, ...chunks);
      },
    };
  },
};

globalThis.crypto = kg_crypto;

globalThis.process = {
  env: {},
  platform: kg_platform,
  arch: kg_arch,
  dataDir: kg_data_dir,
};

return { runTimer: kg_timer_run, defineGlobals };
})();
