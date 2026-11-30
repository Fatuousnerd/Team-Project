import { fmtPrice, fmtQty } from "@/lib/market/format";
import type {
	Account,
	Activity,
	BotStrategy,
	Candle,
	DepthLevel,
	EquityPoint,
	MarketType,
	Order,
	OrderBookSnapshot,
	OrderStatus,
	OrderType,
	Position,
	Quote,
	Strategy,
	Trade,
} from "@/lib/market/types";

const BASE = (
	(import.meta.env.VITE_API_URL as string | undefined) ??
	"http://localhost:3001"
).replace(/\/$/, "");

const WS_BASE = BASE.replace(/^http/, "ws");

export type ConnectionStatus = "connecting" | "live" | "offline";

interface ApiMarket {
	symbol: string;
	name: string;
	market: MarketType;
	bid: number | string;
	ask: number | string;
	last_price: number | string;
	prev_close: number | string;
	high: number | string;
	low: number | string;
	volume: number | string;
	decimals: number;
	spark: Array<number | string>;
	timestamp: string;
}

interface ApiPosition {
	symbol: string;
	quantity: number | string;
	average_price: number | string;
	unrealized_pnl: number | string;
}

interface ApiAccount {
	id: string;
	name: string;
	kind: string;
	balance: number | string;
	equity: number | string;
	margin_used: number | string;
	buying_power: number | string;
	day_pnl: number | string;
	realized_pnl: number | string;
	initial_balance: number | string;
	positions: ApiPosition[];
}

interface ApiOrder {
	id: string;
	account_id: string;
	symbol: string;
	side: "Buy" | "Sell";
	order_type: "Market" | "Limit" | "Stop" | "StopLimit";
	price: number | string | null;
	quantity: number | string;
	filled_quantity: number | string;
	status:
		| "Pending"
		| "Open"
		| "PartiallyFilled"
		| "Filled"
		| "Cancelled"
		| "Rejected";
	created_at: string;
	updated_at: string;
}

interface ApiTrade {
	id: string;
	order_id: string;
	symbol: string;
	market: MarketType;
	side: "Buy" | "Sell";
	price: number | string;
	quantity: number | string;
	decimals: number;
	executed_at: string;
	account_id: string | null;
	account: string | null;
	bot: string | null;
}

interface ApiBot {
	id: string;
	name: string;
	strategy: BotStrategy;
	status: "running" | "paused";
	symbols: string[];
	account_id: string;
	pnl: number;
	pnl_pct: number;
	trades: number;
	win_rate: number;
	max_drawdown: number;
	equity: number;
	spark: number[];
	last_action: string;
	description: string;
	cadence_ms: number;
	risk: "Low" | "Medium" | "High";
}

interface ApiCandle {
	time: number;
	open: number;
	high: number;
	low: number;
	close: number;
	volume: number;
}

interface ApiDepthLevel {
	price: number | string;
	quantity: number | string;
}

export interface Snapshot {
	type: "snapshot";
	markets: ApiMarket[];
	accounts: ApiAccount[];
	orders: ApiOrder[];
	trades: ApiTrade[];
	bots: ApiBot[];
	ts: string;
}

function num(value: unknown): number {
	if (typeof value === "number") return Number.isFinite(value) ? value : 0;
	if (typeof value === "string") {
		const parsed = Number(value);
		return Number.isFinite(parsed) ? parsed : 0;
	}
	return 0;
}

export function mapMarket(market: ApiMarket): Quote {
	return {
		symbol: market.symbol,
		name: market.name,
		market: market.market,
		price: num(market.last_price),
		prevClose: num(market.prev_close),
		high: num(market.high),
		low: num(market.low),
		bid: num(market.bid),
		ask: num(market.ask),
		volume: num(market.volume),
		decimals: market.decimals,
		spark: market.spark.map(num),
	};
}

export function mapAccount(account: ApiAccount): Account {
	const dayPnl = num(account.day_pnl);
	const initial = num(account.initial_balance);
	return {
		id: account.id,
		name: account.name,
		kind: account.kind,
		balance: num(account.balance),
		equity: num(account.equity),
		buyingPower: num(account.buying_power),
		marginUsed: num(account.margin_used),
		dayPnl,
		dayPnlPct: initial > 0 ? (dayPnl / initial) * 100 : 0,
		realizedPnl: num(account.realized_pnl),
	};
}

export function mapPositions(
	accounts: ApiAccount[],
	quotes: Record<string, Quote>,
): Position[] {
	const positions: Position[] = [];
	for (const account of accounts) {
		for (const raw of account.positions) {
			const signed = num(raw.quantity);
			if (signed === 0) continue;
			const quote = quotes[raw.symbol];
			positions.push({
				id: `${account.id}:${raw.symbol}`,
				accountId: account.id,
				symbol: raw.symbol,
				market: quote?.market ?? "Stocks",
				side: signed > 0 ? "Long" : "Short",
				quantity: Math.abs(signed),
				entry: num(raw.average_price),
				decimals: quote?.decimals ?? 2,
			});
		}
	}
	return positions;
}

export function mapOrder(
	order: ApiOrder,
	quotes: Record<string, Quote>,
): Order {
	const quote = quotes[order.symbol];
	const status: OrderStatus =
		order.status === "Filled"
			? "Filled"
			: order.status === "Cancelled" || order.status === "Rejected"
				? "Cancelled"
				: "Open";
	const type: OrderType =
		order.order_type === "Limit"
			? "Limit"
			: order.order_type === "Market"
				? "Market"
				: "Stop";
	return {
		id: order.id,
		symbol: order.symbol,
		market: quote?.market ?? "Stocks",
		side: order.side,
		type,
		quantity: num(order.quantity),
		price: num(order.price ?? quote?.price ?? 0),
		filled: num(order.filled_quantity),
		status,
		createdAt: Date.parse(order.created_at),
		accountId: order.account_id,
		decimals: quote?.decimals ?? 2,
	};
}

export function mapTrade(trade: ApiTrade): Trade {
	return {
		id: trade.id,
		symbol: trade.symbol,
		market: trade.market,
		side: trade.side,
		price: num(trade.price),
		quantity: num(trade.quantity),
		decimals: trade.decimals,
		at: Date.parse(trade.executed_at),
		bot: trade.bot ?? undefined,
		account: trade.account ?? undefined,
	};
}

export function tradeActivity(trade: Trade): Activity {
	return {
		id: `trade-${trade.id}`,
		kind: "fill",
		title: `${trade.symbol} ${trade.side.toLowerCase()} filled`,
		detail: `${fmtQty(trade.quantity)} @ ${fmtPrice(trade.price, trade.market)}${
			trade.bot ? ` · ${trade.bot}` : trade.account ? ` · ${trade.account}` : ""
		}`,
		at: trade.at,
	};
}

export function mapBot(bot: ApiBot, quotes: Record<string, Quote>): Strategy {
	const quote = quotes[bot.symbols[0]];
	return {
		id: bot.id,
		name: bot.name,
		strategy: bot.strategy,
		market: quote?.market ?? "Crypto",
		status: bot.status,
		pnl: bot.pnl,
		pnlPct: bot.pnl_pct,
		trades: bot.trades,
		winRate: bot.win_rate,
		maxDrawdown: bot.max_drawdown,
		timeframe: "1m",
		risk: bot.risk,
		description: bot.description,
		spark: bot.spark,
		symbols: bot.symbols,
		lastAction: bot.last_action,
		cadenceMs: bot.cadence_ms,
	};
}

export function marketBenchmark(
	quotes: Record<string, Quote>,
	base: number,
): number {
	const values = Object.values(quotes);
	if (values.length === 0) return base;
	const change =
		values.reduce((sum, quote) => {
			if (quote.prevClose <= 0) return sum;
			return sum + (quote.price - quote.prevClose) / quote.prevClose;
		}, 0) / values.length;
	return base * (1 + change);
}

export function equityPoint(
	account: Account,
	quotes: Record<string, Quote>,
): EquityPoint {
	return {
		time: Date.now(),
		value: account.equity,
		benchmark: marketBenchmark(quotes, account.equity - account.dayPnl),
	};
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
	const controller = new AbortController();
	const timeout = window.setTimeout(() => controller.abort(), 8_000);
	try {
		const response = await fetch(`${BASE}${path}`, {
			...init,
			signal: controller.signal,
			headers: {
				"Content-Type": "application/json",
				...(init?.headers ?? {}),
			},
		});
		if (!response.ok) {
			const body = await response.text().catch(() => "");
			throw new Error(body || `Request failed (${response.status})`);
		}
		return (await response.json()) as T;
	} finally {
		window.clearTimeout(timeout);
	}
}

export function fetchSnapshot(): Promise<Snapshot> {
	return request<Snapshot>("/snapshot");
}

export function placeOrder(input: {
	accountId: string;
	symbol: string;
	side: "Buy" | "Sell";
	type: "Market" | "Limit" | "Stop";
	quantity: number;
	price?: number;
}): Promise<ApiOrder> {
	return request<ApiOrder>("/orders", {
		method: "POST",
		body: JSON.stringify({
			account_id: input.accountId,
			symbol: input.symbol,
			side: input.side,
			type: input.type,
			price: input.type === "Market" ? null : input.price,
			quantity: input.quantity,
		}),
	});
}

export function cancelOrder(id: string): Promise<ApiOrder> {
	return request<ApiOrder>(`/orders/${id}`, { method: "DELETE" });
}

export function toggleBot(id: string): Promise<ApiBot> {
	return request<ApiBot>(`/bots/${id}/toggle`, { method: "POST" });
}

export function createBot(input: {
	name: string;
	strategy: BotStrategy;
	market: MarketType;
	risk: "Low" | "Medium" | "High";
}): Promise<ApiBot> {
	return request<ApiBot>("/bots", {
		method: "POST",
		body: JSON.stringify({
			name: input.name,
			strategy: input.strategy,
			market: input.market,
			risk: input.risk,
		}),
	});
}

export async function fetchCandles(
	symbol: string,
	interval: string,
	limit = 200,
): Promise<Candle[]> {
	const rows = await request<ApiCandle[]>(
		`/candles/${symbol}?interval=${interval}&limit=${limit}`,
	);
	return rows.map((row) => ({
		time: row.time,
		open: num(row.open),
		high: num(row.high),
		low: num(row.low),
		close: num(row.close),
		volume: num(row.volume),
	}));
}

export async function fetchOrderBook(
	symbol: string,
): Promise<OrderBookSnapshot> {
	const raw = await request<{
		symbol: string;
		bids: ApiDepthLevel[];
		asks: ApiDepthLevel[];
	}>(`/orderbook/${symbol}`);
	const mapLevel = (level: ApiDepthLevel): DepthLevel => ({
		price: num(level.price),
		quantity: num(level.quantity),
	});
	return {
		symbol: raw.symbol,
		bids: raw.bids.map(mapLevel),
		asks: raw.asks.map(mapLevel),
	};
}

interface StreamHandlers {
	onSnapshot: (snapshot: Snapshot) => void;
	onStatus: (status: ConnectionStatus) => void;
}

let socket: WebSocket | null = null;
let retryTimer: number | null = null;
let retryCount = 0;
let handlers: StreamHandlers | null = null;

function openStream() {
	handlers?.onStatus("connecting");
	const ws = new WebSocket(`${WS_BASE}/ws/stream`);
	socket = ws;

	ws.onopen = () => {
		retryCount = 0;
		handlers?.onStatus("live");
	};

	ws.onmessage = (event) => {
		try {
			const data = JSON.parse(event.data) as { type?: string };
			if (data.type === "snapshot") {
				handlers?.onSnapshot(data as Snapshot);
			}
		} catch {
			// Ignore malformed frames; the next snapshot will recover.
		}
	};

	ws.onclose = () => {
		socket = null;
		handlers?.onStatus("offline");
		scheduleRetry();
	};

	ws.onerror = () => {
		ws.close();
	};
}

function scheduleRetry() {
	if (retryTimer !== null) return;
	const delay = Math.min(1_000 * 2 ** retryCount, 8_000);
	retryCount += 1;
	retryTimer = window.setTimeout(() => {
		retryTimer = null;
		openStream();
	}, delay);
}

/** Open the live feed once. Repeated calls just replace the handlers. */
export function connectStream(next: StreamHandlers) {
	handlers = next;
	if (socket || retryTimer !== null) return;
	openStream();
}
