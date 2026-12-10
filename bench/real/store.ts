let seed = 8675309;
function rnd(): number {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

enum Currency {
  USD = "USD",
  EUR = "EUR",
  JPY = "JPY",
}

const enum Flags {
  None = 0,
  Fragile = 1 << 0,
  Perishable = 1 << 1,
  Oversize = 1 << 2,
}

interface Money {
  readonly amount: number;
  readonly currency: Currency;
}

interface Product {
  id: string;
  name: string;
  price: Money;
  stock: number;
  flags: Flags;
  tags?: readonly string[];
}

type Action =
  | { type: "product/add"; product: Product }
  | { type: "stock/adjust"; id: string; delta: number }
  | { type: "cart/add"; cartId: number; id: string; qty: number }
  | { type: "cart/remove"; cartId: number; id: string }
  | { type: "cart/checkout"; cartId: number; currency: Currency }
  | { type: "price/set"; id: string; price: Money };

type Result<T, E = string> = { ok: true; value: T } | { ok: false; error: E };

const ok = <T,>(value: T): Result<T, never> => ({ ok: true, value });
const err = <E,>(error: E): Result<never, E> => ({ ok: false, error });

const RATES: Record<Currency, number> = { [Currency.USD]: 1, [Currency.EUR]: 0.92, [Currency.JPY]: 149.5 };

function convert(m: Money, to: Currency): Money {
  if (m.currency === to) return m;
  const usd = m.amount / RATES[m.currency];
  const amount = to === Currency.JPY ? Math.round(usd * RATES[to]) : Math.round(usd * RATES[to] * 100) / 100;
  return { amount, currency: to };
}

interface CartLine {
  readonly productId: string;
  qty: number;
}

interface Order {
  id: number;
  cartId: number;
  total: Money;
  lines: number;
  shippingClass: "standard" | "special";
}

interface State {
  readonly products: ReadonlyMap<string, Product>;
  readonly carts: ReadonlyMap<number, readonly CartLine[]>;
  readonly orders: readonly Order[];
  readonly errors: number;
}

abstract class Middleware<S> {
  abstract handle(state: S, action: Action, next: (a: Action) => S): S;
}

class Logger extends Middleware<State> {
  public counts = new Map<Action["type"], number>();
  handle(state: State, action: Action, next: (a: Action) => State): State {
    this.counts.set(action.type, (this.counts.get(action.type) ?? 0) + 1);
    return next(action);
  }
}

class Validator extends Middleware<State> {
  rejected = 0;
  handle(state: State, action: Action, next: (a: Action) => State): State {
    switch (action.type) {
      case "cart/add":
        if (action.qty <= 0 || !state.products.has(action.id)) {
          this.rejected++;
          return { ...state, errors: state.errors + 1 };
        }
        break;
      case "price/set":
        if (action.price.amount < 0) {
          this.rejected++;
          return state;
        }
        break;
    }
    return next(action);
  }
}

function reserve(products: Map<string, Product>, lines: readonly CartLine[]): Result<Map<string, Product>> {
  const out = new Map(products);
  for (const { productId, qty } of lines) {
    const p = out.get(productId);
    if (!p) return err(`missing ${productId}`);
    if (p.stock < qty) return err(`insufficient ${productId}`);
    out.set(productId, { ...p, stock: p.stock - qty });
  }
  return ok(out);
}

function reducer(state: State, action: Action): State {
  switch (action.type) {
    case "product/add": {
      const products = new Map(state.products);
      products.set(action.product.id, action.product);
      return { ...state, products };
    }
    case "stock/adjust": {
      const p = state.products.get(action.id);
      if (!p) return { ...state, errors: state.errors + 1 };
      const products = new Map(state.products);
      products.set(p.id, { ...p, stock: Math.max(0, p.stock + action.delta) });
      return { ...state, products };
    }
    case "price/set": {
      const p = state.products.get(action.id);
      if (!p) return state;
      const products = new Map(state.products);
      products.set(p.id, { ...p, price: action.price });
      return { ...state, products };
    }
    case "cart/add": {
      const carts = new Map(state.carts);
      const lines = [...(carts.get(action.cartId) ?? [])];
      const existing = lines.find((l) => l.productId === action.id);
      if (existing) {
        const idx = lines.indexOf(existing);
        lines[idx] = { ...existing, qty: existing.qty + action.qty };
      } else lines.push({ productId: action.id, qty: action.qty });
      carts.set(action.cartId, lines);
      return { ...state, carts };
    }
    case "cart/remove": {
      const lines = state.carts.get(action.cartId);
      if (!lines) return state;
      const carts = new Map(state.carts);
      carts.set(action.cartId, lines.filter((l) => l.productId !== action.id));
      return { ...state, carts };
    }
    case "cart/checkout": {
      const lines = state.carts.get(action.cartId) ?? [];
      if (lines.length === 0) return { ...state, errors: state.errors + 1 };
      const r = reserve(state.products as Map<string, Product>, lines);
      if (!r.ok) return { ...state, errors: state.errors + 1 };
      let total = 0;
      let special = false;
      for (const l of lines) {
        const p = state.products.get(l.productId)!;
        total += convert(p.price, action.currency).amount * l.qty;
        special ||= (p.flags & (Flags.Fragile | Flags.Oversize)) !== 0;
      }
      const carts = new Map(state.carts);
      carts.delete(action.cartId);
      const order: Order = {
        id: state.orders.length + 1,
        cartId: action.cartId,
        total: { amount: Math.round(total * 100) / 100, currency: action.currency },
        lines: lines.length,
        shippingClass: special ? "special" : "standard",
      };
      return { ...state, products: r.value, carts, orders: [...state.orders, order] };
    }
  }
}

class Store<S> {
  private listeners = new Set<(s: S) => void>();
  private dispatchChain: (a: Action) => S;
  constructor(private state: S, private readonly reduce: (s: S, a: Action) => S, middlewares: Middleware<S>[]) {
    let chain = (a: Action): S => (this.state = this.reduce(this.state, a));
    for (const mw of [...middlewares].reverse()) {
      const next = chain;
      chain = (a: Action): S => (this.state = mw.handle(this.state, a, next));
    }
    this.dispatchChain = chain;
  }
  get snapshot(): S {
    return this.state;
  }
  dispatch(a: Action): S {
    const s = this.dispatchChain(a);
    for (const l of this.listeners) l(s);
    return s;
  }
  subscribe(fn: (s: S) => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }
}

function createSelector<S, A, R>(input: (s: S) => A, compute: (a: A) => R): (s: S) => R {
  let lastIn: A | undefined;
  let lastOut: R | undefined;
  let has = false;
  return (s: S) => {
    const a = input(s);
    if (has && a === lastIn) return lastOut as R;
    lastIn = a;
    lastOut = compute(a);
    has = true;
    return lastOut;
  };
}

const selectRevenue = createSelector(
  (s: State) => s.orders,
  (orders) => {
    const by: Partial<Record<Currency, number>> = {};
    for (const o of orders) by[o.total.currency] = (by[o.total.currency] ?? 0) + o.total.amount;
    return by;
  },
);
const selectLowStock = createSelector(
  (s: State) => s.products,
  (ps) => [...ps.values()].filter((p) => p.stock < 5).length,
);

function run(): string {
  const logger = new Logger();
  const validator = new Validator();
  const store = new Store<State>({ products: new Map(), carts: new Map(), orders: [], errors: 0 }, reducer, [logger, validator]);
  let notifications = 0;
  let lowStockSum = 0;
  const unsubscribe = store.subscribe(() => notifications++);
  store.subscribe((s) => (lowStockSum += selectLowStock(s)));
  const currencies = [Currency.USD, Currency.EUR, Currency.JPY] as const;
  const ids: string[] = [];
  for (let i = 0; i < 300; i++) {
    const id = `p-${i.toString(36)}`;
    ids.push(id);
    store.dispatch({
      type: "product/add",
      product: { id, name: `Product ${i}`, price: { amount: Math.round(rnd() * 10000) / 100, currency: currencies[i % 3] }, stock: (rnd() * 40) | 0, flags: (i % 7 === 0 ? Flags.Fragile : Flags.None) | (i % 11 === 0 ? Flags.Oversize : Flags.None), tags: i % 2 ? ["a"] : undefined },
    });
  }
  for (let i = 0; i < 6000; i++) {
    const r = rnd();
    const cartId = (rnd() * 50) | 0;
    const id = ids[(rnd() * ids.length) | 0];
    if (r < 0.55) store.dispatch({ type: "cart/add", cartId, id: rnd() < 0.02 ? "nope" : id, qty: rnd() < 0.02 ? 0 : 1 + ((rnd() * 3) | 0) });
    else if (r < 0.65) store.dispatch({ type: "cart/remove", cartId, id });
    else if (r < 0.8) store.dispatch({ type: "cart/checkout", cartId, currency: currencies[(rnd() * 3) | 0] });
    else if (r < 0.92) store.dispatch({ type: "stock/adjust", id, delta: ((rnd() * 20) | 0) - 5 });
    else store.dispatch({ type: "price/set", id, price: { amount: rnd() < 0.05 ? -1 : Math.round(rnd() * 5000) / 100, currency: currencies[i % 3] } });
    if (i === 3000) unsubscribe();
  }
  const s = store.snapshot;
  const rev = selectRevenue(s);
  const revStr = (Object.keys(rev) as Currency[]).sort().map((c) => `${c}:${rev[c]!.toFixed(2)}`).join("/");
  const special = s.orders.filter((o) => o.shippingClass === "special").length;
  const counts = [...logger.counts.entries()].sort().map(([k, v]) => `${k}=${v}`).join(";");
  return [s.orders.length, s.errors, special, revStr, validator.rejected, notifications, lowStockSum, counts].join(",");
}

const t = Date.now();
let out = "";
for (let rep = 0; rep < 4; rep++) out = run();
console.log("store_ts", out, Date.now() - t);
