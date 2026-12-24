// Stand-ins for a browser's `document` and `window`, just large enough to run
// a page's script on the HTML the server sent, with its requests going to that
// server. `page.rs` drives it.
//
// Glue only: it holds no scenario, no expected value and no assertion. It is
// strict, so that a script cannot pass by luck: using a member that is not
// here, or leaving a form to the browser to post, throws.

const VOID = new Set(['area', 'base', 'br', 'col', 'hr', 'img', 'input', 'link', 'meta', 'source', 'wbr']);
// Their content is text, `noscript`'s because scripting is on.
const RAW = new Set(['noscript', 'script', 'style', 'textarea', 'title']);
const ENTITIES = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: '\u00a0' };

const decode = (text) =>
  text.replace(/&(?:#x([0-9a-f]+)|#([0-9]+)|([a-z]+));/gi, (whole, hex, decimal, name) => {
    if (hex) return String.fromCodePoint(parseInt(hex, 16));
    if (decimal) return String.fromCodePoint(Number(decimal));
    return ENTITIES[name] ?? whole;
  });

/** `target`, throwing when a member it does not have is read or set. */
const strict = (target, what) =>
  new Proxy(target, {
    get(object, key) {
      // Resolving a promise with an object asks whether it is one itself.
      if (key === 'then') return undefined;
      if (typeof key === 'string' && !(key in object)) throw new Error(`${what} has no \`${key}\` here`);
      const member = Reflect.get(object, key, object);
      return typeof member === 'function' ? member.bind(object) : member;
    },
    set(object, key, value) {
      if (!(key in object)) throw new Error(`${what} has no \`${String(key)}\` here`);
      return Reflect.set(object, key, value, object);
    },
  });

class Element {
  #listeners = new Map();
  #value;
  // Whether an option is selected, or a radio or checkbox checked, once
  // somebody has chosen in its group.
  #chosen;

  constructor(tag, attributes = {}) {
    this.tag = tag;
    this.attributes = attributes;
    this.children = [];
    this.parent = null;
    this.self = strict(this, `<${tag}>`);
  }

  get hidden() { return 'hidden' in this.attributes; }
  set hidden(on) { this.#flag('hidden', on); }
  get disabled() { return 'disabled' in this.attributes; }
  set disabled(on) { this.#flag('disabled', on); }
  #flag(name, on) {
    if (on) this.attributes[name] = '';
    else delete this.attributes[name];
  }

  get type() { return this.attributes.type ?? (this.tag === 'input' ? 'text' : this.tag); }
  get tagName() { return this.tag.toUpperCase(); }
  get defaultValue() { return this.tag === 'textarea' ? this.textContent : (this.attributes.value ?? ''); }
  get defaultChecked() { return 'checked' in this.attributes; }
  get checked() { return this.#chosen ?? this.defaultChecked; }
  get multiple() { return 'multiple' in this.attributes; }
  /** A select's options. */
  get options() { return [...this.descendants()].filter((at) => at.tag === 'option').map((at) => at.self); }
  get defaultSelected() { return 'selected' in this.attributes; }
  get selected() {
    if (this.#chosen !== undefined) return this.#chosen;
    const select = this.parent;
    const options = [...select.descendants()].filter((at) => at.tag === 'option');
    return this.defaultSelected || (!select.multiple && !options.some((at) => at.defaultSelected) && options[0] === this);
  }
  /**
   * Chooses this option, radio or checkbox as a click does, where `group`
   * holds those of which one at a time is chosen, this one among them.
   */
  choose(group) {
    if (group) for (const one of group) one.#chosen = one === this;
    else this.#chosen = !(this.tag === 'option' ? this.selected : this.checked);
  }
  getAttribute(name) { return this.attributes[name] ?? null; }

  get className() { return this.attributes.class ?? ''; }
  set className(name) { this.attributes.class = String(name); }
  get value() { return this.#value ?? this.defaultValue; }
  set value(value) { this.#value = String(value); }
  get textContent() {
    return this.children.map((child) => (typeof child === 'string' ? child : child.textContent)).join('');
  }
  set textContent(text) { this.replaceChildren(String(text)); }

  append(...nodes) {
    for (const node of nodes) {
      if (typeof node === 'string') {
        this.children.push(node);
      } else {
        const child = node.self.raw();
        child.parent = this;
        this.children.push(child);
      }
    }
  }
  replaceChildren(...nodes) {
    this.children = [];
    this.append(...nodes);
  }
  raw() { return this; }

  addEventListener(type, listener) {
    this.#listeners.set(type, [...(this.#listeners.get(type) ?? []), listener]);
  }
  dispatch(type) {
    let prevented = false;
    const event = { preventDefault: () => { prevented = true; } };
    for (const listener of this.#listeners.get(type) ?? []) listener(strict(event, 'the event'));
    return prevented;
  }
  focus() {}

  *descendants() {
    for (const child of this.children) {
      if (typeof child === 'string') continue;
      yield child;
      yield* child.descendants();
    }
  }
  /**
   * The elements `selector` selects: one attribute in brackets, with a value
   * or without, or tags.
   */
  all(selector) {
    if (/^[a-z]+(, [a-z]+)*$/.test(selector)) {
      const tags = selector.split(', ');
      return [...this.descendants()].filter((element) => tags.includes(element.tag));
    }
    const named = /^\[([a-z-]+)(?:=([a-z-]+))?\]$/.exec(selector);
    if (!named) throw new Error(`\`${selector}\` is no selector here`);
    const [, name, value] = named;
    return [...this.descendants()].filter(
      ({ attributes }) => name in attributes && (value === undefined || attributes[name] === value),
    );
  }
  querySelector(selector) { return this.all(selector)[0]?.self ?? null; }
  querySelectorAll(selector) { return this.all(selector).map((element) => element.self); }
}

/** The tree of `html`: its elements with their attributes, and its text. */
function parse(html) {
  const root = new Element('#document');
  let open = root;
  const token =
    /<!--[\s\S]*?-->|<![^>]*>|<\/([a-z][^\s>]*)\s*>|<([a-z][^\s/>]*)((?:\s+[^\s=/>]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'>]+))?)*)\s*(\/?)>/gi;
  let from = 0;
  for (let match; (match = token.exec(html)); ) {
    if (match.index > from) open.append(decode(html.slice(from, match.index)));
    from = token.lastIndex;
    const [, closed, opened, attributes, selfClosed] = match;
    if (closed) {
      let element = open;
      while (element && element.tag !== closed.toLowerCase()) element = element.parent;
      if (element) open = element.parent;
    } else if (opened) {
      const tag = opened.toLowerCase();
      const given = {};
      for (const [, name, double, single, bare] of attributes.matchAll(
        /([^\s=/>]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?/g,
      )) {
        given[name.toLowerCase()] = decode(double ?? single ?? bare ?? '');
      }
      const element = new Element(tag, given);
      open.append(element);
      if (RAW.has(tag)) {
        const end = html.toLowerCase().indexOf(`</${tag}`, from);
        element.append(html.slice(from, end));
        from = token.lastIndex = html.indexOf('>', end) + 1;
      } else if (!VOID.has(tag) && !selfClosed) {
        open = element;
      }
    }
  }
  return root;
}

/**
 * The page `html` once its script `script` has run, whose requests go to
 * `origin`. Every action settles the requests it starts, and what the script
 * does with their answers, before it returns.
 */
export async function open(html, script, origin) {
  const root = parse(html);
  const requests = [];
  let outstanding = 0;
  let reloads = 0;

  const send = async (path, options) => {
    if (!path.startsWith('/')) throw new Error(`\`${path}\` is not a path of the server`);
    requests.push({ method: options.method, path, headers: options.headers, body: options.body });
    outstanding += 1;
    try {
      const answer = await fetch(origin + path, options);
      const text = await answer.text();
      const read = { ok: answer.ok, status: answer.status, json: async () => JSON.parse(text) };
      return strict(read, 'the answer');
    } finally {
      outstanding -= 1;
    }
  };
  const settle = async () => {
    do await new Promise((resolve) => setImmediate(resolve));
    while (outstanding > 0);
    await new Promise((resolve) => setImmediate(resolve));
  };

  const find = (selector) => {
    const [found] = root.all(selector);
    if (!found) throw new Error(`the page has no ${selector}`);
    return found;
  };
  const above = (element, test) => {
    for (let at = element; at; at = at.parent) if (test(at)) return at;
    return null;
  };
  const isShown = (element) => !above(element, (at) => at.hidden);
  const submitForm = (form) => {
    // As in a browser, a disabled submit button keeps Enter from submitting.
    const button = [...form.descendants()].find((at) => at.tag === 'button' && at.attributes.type === 'submit');
    if (button?.disabled) return;
    if (!form.dispatch('submit')) throw new Error('the browser would have posted the form');
  };
  const pressed = (selector) => {
    const element = find(selector);
    if (!isShown(element)) throw new Error(`${selector} is not shown`);
    return element;
  };

  const document = strict(
    {
      addEventListener: (type, listener) => root.addEventListener(type, listener),
      querySelector: (selector) => root.querySelector(selector),
      querySelectorAll: (selector) => root.querySelectorAll(selector),
      createElement: (tag) => new Element(tag).self,
    },
    'document',
  );
  const location = strict({ reload: () => { reloads += 1; } }, 'location');
  const window = strict({ location }, 'window');
  new Function('document', 'window', 'fetch', script)(document, window, send);
  root.dispatch('DOMContentLoaded');
  await settle();

  return {
    /** Presses each of `selectors` in turn, before any request is answered. */
    click: async (...selectors) => {
      for (const selector of selectors) {
        const element = pressed(selector);
        if (element.disabled) continue;
        element.dispatch('click');
        const form = above(element, (at) => at.tag === 'form');
        if (form && element.attributes.type === 'submit') submitForm(form);
      }
      await settle();
    },
    /** Submits a form as Enter in one of its fields does. */
    submit: async (selector) => {
      submitForm(pressed(selector));
      await settle();
    },
    fill: (selector, value) => { pressed(selector).value = value; },
    /** Chooses an option of a select, a radio or a checkbox. */
    choose: (selector) => {
      const chosen = pressed(selector);
      const within = (tag) => above(chosen, (at) => at.tag === tag) ?? root;
      if (chosen.tag === 'option') {
        const select = within('select');
        chosen.choose(select.multiple ? null : select.all('option'));
      } else if (chosen.type === 'radio') {
        const { name } = chosen.attributes;
        const inputs = within('form').all('input');
        chosen.choose(inputs.filter((at) => at.type === 'radio' && at.attributes.name === name));
      } else if (chosen.type === 'checkbox') {
        chosen.choose(null);
      } else {
        throw new Error(`${selector} is nothing to choose`);
      }
    },
    value: (selector) => find(selector).value,
    text: (selector) => find(selector).textContent.replace(/\s+/g, ' ').trim(),
    shown: (selector) => isShown(find(selector)),
    disabled: (selector) => find(selector).disabled,
    requests: () => requests,
    reloads: () => reloads,
  };
}
