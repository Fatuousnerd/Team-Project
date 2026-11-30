export type MarketType = "Stocks" | "Forex" | "Crypto";

export type OrderSide = "Buy" | "Sell";
export type OrderType = "Market" | "Limit" | "Stop";
export type OrderStatus = "Open" | "Filled" | "Cancelled";

export const TIMEFRAMES = ["1m", "5m", "15m", "1h", "1d"] as const;
export type Timeframe = (typeof TIMEFRAMES)[number];

export const EQUITY_RANGES = ["1D", "1W", "1M", "1Y"] as const;
export type EquityRange = (typeof EQUITY_RANGES)[number];

export interface Instrument {
	symbol: string;
	name: string;
	market: MarketType;
	price: number;
	volatility: number;
	decimals: number;
}

export interface Quote {
	symbol: string;
	name: string;
	market: MarketType;
	price: number;
	prevClose: number;
	high: number;
	low: number;
	bid: number;
	ask: number;
	volume: number;
	decimals: number;
	spark: number[];
}

export interface Candle {
	time: number;
	open: number;
	high: number;
	low: number;
	close: number;
	volume: number;
}

export interface DepthLevel {
	price: number;
	quantity: number;
}

export interface OrderBookSnapshot {
	symbol: string;
	bids: DepthLevel[];
	asks: DepthLevel[];
}

export interface Position {
	id: string;
	accountId: string;
	symbol: string;
	market: MarketType;
	side: "Long" | "Short";
	quantity: number;
	entry: number;
	decimals: number;
}

export interface Order {
	id: string;
	symbol: string;
	market: MarketType;
	side: OrderSide;
	type: OrderType;
	quantity: number;
	price: number;
	filled: number;
	status: OrderStatus;
	createdAt: number;
	accountId: string;
	decimals: number;
}

export interface Account {
	id: string;
	name: string;
	kind: string;
	balance: number;
	equity: number;
	buyingPower: number;
	marginUsed: number;
	dayPnl: number;
	dayPnlPct: number;
	realizedPnl: number;
}

export interface User {
	id: string;
	email: string;
	displayName: string;
	createdAt: number;
}

export interface CashEntry {
	id: string;
	accountId: string;
	kind: "deposit" | "withdrawal";
	amount: number;
	at: number;
}

export interface AuthPayload {
	token: string;
	user: User;
	accounts: Account[];
}

export interface CashResult {
	account: Account;
	transaction: CashEntry;
}

export type StrategyStatus = "running" | "paused";

export type BotStrategy =
	| "momentum"
	| "mean_reversion"
	| "breakout"
	| "noise"
	| "quoter";

export interface Strategy {
	id: string;
	name: string;
	strategy: BotStrategy;
	market: MarketType;
	status: StrategyStatus;
	pnl: number;
	pnlPct: number;
	trades: number;
	winRate: number;
	maxDrawdown: number;
	timeframe: Timeframe;
	risk: "Low" | "Medium" | "High";
	description: string;
	spark: number[];
	symbols: string[];
	lastAction: string;
	cadenceMs: number;
}

export type ActivityKind = "fill" | "bot" | "alert" | "system";

export interface Activity {
	id: string;
	kind: ActivityKind;
	title: string;
	detail: string;
	at: number;
}

export interface Trade {
	id: string;
	symbol: string;
	market: MarketType;
	side: OrderSide;
	price: number;
	quantity: number;
	decimals: number;
	at: number;
	bot?: string;
	account?: string;
}

export interface EquityPoint {
	time: number;
	value: number;
	benchmark: number;
}

export interface NewOrder {
	symbol: string;
	side: OrderSide;
	type: OrderType;
	quantity: number;
	price?: number;
}

export interface NewStrategy {
	name: string;
	strategy: BotStrategy;
	market: MarketType;
	risk: Strategy["risk"];
}
