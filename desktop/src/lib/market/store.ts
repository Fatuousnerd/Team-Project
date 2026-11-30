import { create } from "zustand";
import {
	ApiError,
	cancelOrder as apiCancelOrder,
	createAccount as apiCreateAccount,
	createBot as apiCreateBot,
	login as apiLogin,
	logout as apiLogout,
	moveCash as apiMoveCash,
	placeOrder as apiPlaceOrder,
	register as apiRegister,
	toggleBot as apiToggleBot,
	type ConnectionStatus,
	connectStream,
	disconnectStream,
	fetchMe,
	fetchSnapshot,
	getAuthToken,
	mapAccount,
	mapBot,
	mapCash,
	mapMarket,
	mapOrder,
	mapPositions,
	mapTrade,
	type Snapshot,
	setAuthToken,
	tradeActivity,
} from "@/lib/market/api";
import { fmtMoney } from "@/lib/market/format";
import type {
	Account,
	Activity,
	AuthPayload,
	CashEntry,
	NewOrder,
	NewStrategy,
	Order,
	Position,
	Quote,
	Strategy,
	Trade,
	User,
} from "@/lib/market/types";

const TOKEN_KEY = "meridian.auth.token";
const BOT_KIND = "Bot sleeve";

export const EMPTY_ACCOUNT: Account = {
	id: "",
	name: "Loading account",
	kind: "Paper trading",
	balance: 0,
	equity: 0,
	buyingPower: 0,
	marginUsed: 0,
	dayPnl: 0,
	dayPnlPct: 0,
	realizedPnl: 0,
};

interface MarketStore {
	quotes: Record<string, Quote>;
	accounts: Account[];
	activeAccountId: string;
	positions: Position[];
	allPositions: Position[];
	orders: Order[];
	strategies: Strategy[];
	activity: Activity[];
	trades: Trade[];
	cash: CashEntry[];
	connection: ConnectionStatus;
	latency: number;
	lastTick: number;
	hydrated: boolean;
	error: string | null;
	user: User | null;
	token: string | null;
	authReady: boolean;
	bootstrapAuth: () => Promise<void>;
	login: (email: string, password: string) => Promise<void>;
	register: (input: {
		email: string;
		password: string;
		displayName: string;
	}) => Promise<void>;
	logout: () => Promise<void>;
	setupAccount: (input: {
		name: string;
		startingBalance: number;
		kind: string;
	}) => Promise<void>;
	deposit: (amount: number) => Promise<void>;
	withdraw: (amount: number) => Promise<void>;
	setActiveAccount: (id: string) => void;
	applySnapshot: (snapshot: Snapshot) => void;
	setConnection: (status: ConnectionStatus) => void;
	refresh: () => Promise<void>;
	placeOrder: (input: NewOrder) => Promise<Order | null>;
	cancelOrder: (id: string) => Promise<void>;
	toggleStrategy: (id: string) => Promise<void>;
	addStrategy: (input: NewStrategy) => Promise<void>;
}

function notice(
	kind: Activity["kind"],
	title: string,
	detail: string,
): Activity {
	return {
		id: `notice-${crypto.randomUUID()}`,
		kind,
		title,
		detail,
		at: Date.now(),
	};
}

function mergeActivity(
	locals: Activity[],
	trades: Trade[],
	limit = 40,
): Activity[] {
	const seen = new Set<string>();
	const merged: Activity[] = [];
	for (const item of [...locals, ...trades.map(tradeActivity)]) {
		if (seen.has(item.id)) continue;
		seen.add(item.id);
		merged.push(item);
	}
	merged.sort((a, b) => b.at - a.at);
	return merged.slice(0, limit);
}

function quotesBySymbol(snapshot: Snapshot): Record<string, Quote> {
	const quotes: Record<string, Quote> = {};
	for (const market of snapshot.markets) {
		quotes[market.symbol] = mapMarket(market);
	}
	return quotes;
}

function buildSnapshotState(snapshot: Snapshot, current: MarketStore) {
	const quotes = quotesBySymbol(snapshot);
	const accounts = snapshot.accounts
		.filter((account) => account.kind !== BOT_KIND)
		.map(mapAccount);
	const activeAccountId =
		accounts.find((account) => account.id === current.activeAccountId)?.id ??
		accounts[0]?.id ??
		"";
	const allPositions = mapPositions(snapshot.accounts, quotes);
	const positions = allPositions.filter(
		(position) => position.accountId === activeAccountId,
	);
	const humanAccounts = new Set(accounts.map((account) => account.id));
	const orders = snapshot.orders
		.filter((order) => humanAccounts.has(order.account_id))
		.map((order) => mapOrder(order, quotes))
		.sort((a, b) => b.createdAt - a.createdAt);
	const strategies = snapshot.bots.map((bot) => mapBot(bot, quotes));
	const trades = snapshot.trades.map(mapTrade);
	const cash = (snapshot.cash ?? []).map(mapCash);
	const locals = current.activity.filter(
		(item) => !item.id.startsWith("trade-"),
	);

	return {
		quotes,
		accounts,
		activeAccountId,
		positions,
		allPositions,
		orders,
		strategies,
		trades,
		cash,
		activity: mergeActivity(locals, trades),
		lastTick: Date.now(),
		hydrated: true,
	};
}

let started = false;
let bootStarted = false;

/** Open the engine feed exactly once per signed-in session. */
export function startMarketStream() {
	if (started || !getAuthToken()) return;
	started = true;

	connectStream({
		onSnapshot: (snapshot) => useMarketStore.getState().applySnapshot(snapshot),
		onStatus: (status) => useMarketStore.getState().setConnection(status),
	});

	void useMarketStore.getState().refresh();
}

export function stopMarketStream() {
	started = false;
	disconnectStream();
}

function persistToken(token: string | null) {
	setAuthToken(token);
	if (token) {
		localStorage.setItem(TOKEN_KEY, token);
	} else {
		localStorage.removeItem(TOKEN_KEY);
	}
}

function authState(payload: AuthPayload) {
	persistToken(payload.token);
	return {
		user: payload.user,
		token: payload.token,
		accounts: payload.accounts,
		activeAccountId: payload.accounts[0]?.id ?? "",
		positions: [],
		allPositions: [],
		orders: [],
		cash: [],
		authReady: true,
	};
}

function signedOutState() {
	return {
		user: null,
		token: null,
		accounts: [],
		activeAccountId: "",
		positions: [],
		allPositions: [],
		orders: [],
		strategies: [],
		activity: [],
		trades: [],
		cash: [],
		quotes: {},
		connection: "connecting" as ConnectionStatus,
		latency: 18,
		hydrated: false,
		error: null,
		authReady: true,
	};
}

export const useMarketStore = create<MarketStore>((set, get) => ({
	quotes: {},
	accounts: [],
	activeAccountId: "",
	positions: [],
	allPositions: [],
	orders: [],
	strategies: [],
	activity: [],
	trades: [],
	cash: [],
	connection: "connecting",
	latency: 18,
	lastTick: Date.now(),
	hydrated: false,
	error: null,
	user: null,
	token: null,
	authReady: false,

	bootstrapAuth: async () => {
		if (bootStarted) return;
		bootStarted = true;
		const token = localStorage.getItem(TOKEN_KEY);
		if (!token) {
			set({ authReady: true });
			return;
		}
		setAuthToken(token);
		try {
			const me = await fetchMe();
			set({
				user: me.user,
				token,
				accounts: me.accounts,
				activeAccountId: me.accounts[0]?.id ?? "",
				authReady: true,
			});
			void get().refresh();
		} catch {
			persistToken(null);
			set({ authReady: true });
		}
	},

	login: async (email, password) => {
		const payload = await apiLogin(email, password);
		set(authState(payload));
		void get().refresh();
	},

	register: async (input) => {
		const payload = await apiRegister(input);
		set(authState(payload));
	},

	logout: async () => {
		try {
			await apiLogout();
		} catch {
			// The local session is cleared even if the server is unreachable.
		}
		persistToken(null);
		stopMarketStream();
		set(signedOutState());
	},

	setupAccount: async (input) => {
		const account = await apiCreateAccount(input);
		set((state) => ({
			accounts: [account, ...state.accounts],
			activeAccountId: account.id,
			positions: [],
			allPositions: [],
		}));
		await get().refresh();
	},

	deposit: async (amount) => {
		await moveCash(get, set, amount, "deposit");
	},

	withdraw: async (amount) => {
		await moveCash(get, set, amount, "withdraw");
	},

	setActiveAccount: (id) => {
		const state = get();
		if (!state.accounts.some((account) => account.id === id)) return;
		set({
			activeAccountId: id,
			positions: state.allPositions.filter(
				(position) => position.accountId === id,
			),
		});
		void get().refresh();
	},

	applySnapshot: (snapshot) => {
		set((state) => buildSnapshotState(snapshot, state));
	},

	setConnection: (status) => set({ connection: status }),

	refresh: async () => {
		if (!getAuthToken()) return;
		const startedAt = performance.now();
		try {
			const snapshot = await fetchSnapshot();
			const latency = Math.max(3, Math.round(performance.now() - startedAt));
			set((state) => ({
				...buildSnapshotState(snapshot, state),
				latency,
				connection: state.connection === "offline" ? "live" : state.connection,
				error: null,
			}));
		} catch (error) {
			if (error instanceof ApiError && error.status === 401) {
				persistToken(null);
				stopMarketStream();
				set(signedOutState());
				return;
			}
			set({
				connection: "offline",
				error:
					error instanceof Error ? error.message : "Could not reach the engine",
			});
		}
	},

	placeOrder: async (input) => {
		const state = get();
		if (!state.activeAccountId) {
			throw new Error("Choose an account before placing an order.");
		}
		const raw = await apiPlaceOrder({
			accountId: state.activeAccountId,
			symbol: input.symbol,
			side: input.side,
			type: input.type,
			quantity: input.quantity,
			price: input.price,
		});
		const order = mapOrder(raw, get().quotes);
		set((current) => ({
			orders: [order, ...current.orders.filter((item) => item.id !== order.id)],
			activity: [
				notice(
					"fill",
					`${input.symbol} ${input.side.toLowerCase()} submitted`,
					`${order.type} · ${order.status.toLowerCase()} · paper account`,
				),
				...current.activity,
			].slice(0, 40),
		}));
		void get().refresh();
		return order;
	},

	cancelOrder: async (id) => {
		const raw = await apiCancelOrder(id);
		const order = mapOrder(raw, get().quotes);
		set((current) => ({
			orders: current.orders.map((item) =>
				item.id === order.id ? order : item,
			),
			activity: [
				notice(
					"system",
					`${order.symbol} order cancelled`,
					`${order.side} ${order.quantity} · paper account`,
				),
				...current.activity,
			].slice(0, 40),
		}));
		void get().refresh();
	},

	toggleStrategy: async (id) => {
		const raw = await apiToggleBot(id);
		const bot = mapBot(raw, get().quotes);
		set((state) => ({
			strategies: state.strategies.map((item) =>
				item.id === bot.id ? bot : item,
			),
			activity: [
				notice(
					"bot",
					`${bot.name} ${bot.status === "running" ? "started" : "paused"}`,
					`${bot.strategy.replace("_", " ")} · ${bot.symbols.join(", ")}`,
				),
				...state.activity,
			].slice(0, 40),
		}));
		void get().refresh();
	},

	addStrategy: async (input) => {
		const raw = await apiCreateBot({
			name: input.name,
			strategy: input.strategy,
			market: input.market,
			risk: input.risk,
		});
		const bot = mapBot(raw, get().quotes);
		set((state) => ({
			strategies: [bot, ...state.strategies],
			activity: [
				notice(
					"bot",
					`${bot.name} created`,
					`${bot.strategy.replace("_", " ")} · ${bot.symbols.join(", ")} · paused`,
				),
				...state.activity,
			].slice(0, 40),
		}));
		void get().refresh();
	},
}));

async function moveCash(
	get: () => MarketStore,
	set: (
		partial:
			| Partial<MarketStore>
			| ((state: MarketStore) => Partial<MarketStore>),
	) => void,
	amount: number,
	kind: "deposit" | "withdraw",
) {
	const state = get();
	const account = state.accounts.find(
		(item) => item.id === state.activeAccountId,
	);
	if (!account) throw new Error("Choose an account first.");
	if (!Number.isFinite(amount) || amount <= 0) {
		throw new Error("Enter an amount greater than zero.");
	}
	const result = await apiMoveCash(account.id, kind, amount);
	set((current) => ({
		accounts: current.accounts.map((item) =>
			item.id === result.account.id ? result.account : item,
		),
		cash: [
			result.transaction,
			...current.cash.filter((item) => item.id !== result.transaction.id),
		],
		activity: [
			notice(
				"system",
				kind === "deposit" ? "Deposit complete" : "Withdrawal complete",
				`${kind === "deposit" ? "+" : "-"}${fmtMoney(amount)} · ${account.name}`,
			),
			...current.activity,
		].slice(0, 40),
	}));
	void get().refresh();
}
