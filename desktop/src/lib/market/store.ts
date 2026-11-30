import { create } from "zustand";
import {
	cancelOrder as apiCancelOrder,
	createBot as apiCreateBot,
	placeOrder as apiPlaceOrder,
	toggleBot as apiToggleBot,
	type ConnectionStatus,
	connectStream,
	fetchSnapshot,
	mapAccount,
	mapBot,
	mapMarket,
	mapOrder,
	mapPositions,
	mapTrade,
	type Snapshot,
	tradeActivity,
} from "@/lib/market/api";
import type {
	Account,
	Activity,
	NewOrder,
	NewStrategy,
	Order,
	Position,
	Quote,
	Strategy,
	Trade,
} from "@/lib/market/types";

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

const BOT_KIND = "Bot sleeve";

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
	connection: ConnectionStatus;
	latency: number;
	lastTick: number;
	hydrated: boolean;
	error: string | null;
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
		activity: mergeActivity(locals, trades),
		lastTick: Date.now(),
		hydrated: true,
	};
}

let started = false;

/** Open the engine feed exactly once per page load. */
export function startMarketStream() {
	if (started) return;
	started = true;

	connectStream({
		onSnapshot: (snapshot) => useMarketStore.getState().applySnapshot(snapshot),
		onStatus: (status) => useMarketStore.getState().setConnection(status),
	});

	void useMarketStore.getState().refresh();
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
	connection: "connecting",
	latency: 18,
	lastTick: Date.now(),
	hydrated: false,
	error: null,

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
