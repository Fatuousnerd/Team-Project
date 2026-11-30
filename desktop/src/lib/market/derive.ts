import type {
	Account,
	EquityPoint,
	EquityRange,
	Position,
	Quote,
	Strategy,
} from "@/lib/market/types";

export function quoteChange(quote: Quote) {
	return ((quote.price - quote.prevClose) / quote.prevClose) * 100;
}

export function positionStats(position: Position, quote: Quote | undefined) {
	const price = quote?.price ?? position.entry;
	const direction = position.side === "Long" ? 1 : -1;
	const pnl = (price - position.entry) * position.quantity * direction;
	const notional = position.entry * position.quantity;
	const value = price * position.quantity;
	return {
		price,
		value,
		pnl,
		pnlPct: notional === 0 ? 0 : (pnl / notional) * 100,
	};
}

export function portfolioStats(
	account: Account,
	positions: Position[],
	quotes: Record<string, Quote>,
) {
	let unrealized = 0;
	let exposure = 0;

	for (const position of positions) {
		const stats = positionStats(position, quotes[position.symbol]);
		unrealized += stats.pnl;
		exposure += Math.abs(stats.value);
	}

	const equity = account.balance + unrealized;
	return {
		equity,
		unrealized,
		exposure,
		openPositions: positions.length,
		buyingPower: account.buyingPower,
	};
}

export function allocationByMarket(
	positions: Position[],
	quotes: Record<string, Quote>,
) {
	const buckets = new Map<string, number>();
	for (const position of positions) {
		const stats = positionStats(position, quotes[position.symbol]);
		buckets.set(
			position.market,
			(buckets.get(position.market) ?? 0) + Math.abs(stats.value),
		);
	}
	return [...buckets.entries()]
		.map(([name, value]) => ({ name, value }))
		.sort((a, b) => b.value - a.value);
}

export function strategyStats(strategies: Strategy[]) {
	const running = strategies.filter((s) => s.status === "running").length;
	const pnl = strategies.reduce((sum, s) => sum + s.pnl, 0);
	const trades = strategies.reduce((sum, s) => sum + s.trades, 0);
	const weightedWins = strategies.reduce(
		(sum, s) => sum + s.winRate * s.trades,
		0,
	);
	return {
		running,
		paused: strategies.length - running,
		pnl,
		trades,
		winRate: trades === 0 ? 0 : weightedWins / trades,
	};
}

export function marketStatus() {
	const hour = new Date().getHours();
	const weekday = new Date().getDay();
	const isWeekend = weekday === 0 || weekday === 6;
	const isOpen = !isWeekend && hour >= 9 && hour < 16;
	return isOpen ? "Markets open" : "Markets closed";
}

const CURVE_CONFIG: Record<
	EquityRange,
	{ points: number; stepMs: number; wobble: number }
> = {
	"1D": { points: 78, stepMs: 15 * 60_000, wobble: 0.4 },
	"1W": { points: 84, stepMs: 2 * 60 * 60_000, wobble: 0.7 },
	"1M": { points: 90, stepMs: 8 * 60 * 60_000, wobble: 1.0 },
	"1Y": { points: 120, stepMs: 3 * 24 * 60 * 60_000, wobble: 1.4 },
};

function hashUnit(seed: string, index: number) {
	let hash = 2_166_136_261;
	const value = `${seed}:${index}`;
	for (let i = 0; i < value.length; i += 1) {
		hash ^= value.charCodeAt(i);
		hash = Math.imul(hash, 16_777_619);
	}
	return ((hash >>> 0) % 10_000) / 10_000;
}

/**
 * A smooth, deterministic equity curve anchored to the account's real equity
 * and day P&L. The shape is a seeded Brownian bridge, so it meanders like a
 * real track record instead of repeating a sine ripple. Endpoints are real.
 */
export function makeEquityCurve(
	range: EquityRange,
	account: Account,
	benchmarkPct = 0,
): EquityPoint[] {
	const end = account.equity || account.balance;
	const start = Math.max(1, end - account.dayPnl);
	const config = CURVE_CONFIG[range];
	const now = Date.now();
	const change = end - start;
	const amplitude = Math.max(Math.abs(change), end * 0.003) * config.wobble;
	const seed = `${range}:${account.id}`;

	const walk = (salt: string) => {
		const steps: number[] = [];
		let acc = 0;
		for (let index = 0; index < config.points; index += 1) {
			acc += hashUnit(`${seed}:${salt}`, index) - 0.5;
			steps.push(acc);
		}
		const last = steps[config.points - 1] || 1;
		const bridge = steps.map(
			(value, index) => value - (index / (config.points - 1)) * last,
		);
		const maxAbs = Math.max(...bridge.map((value) => Math.abs(value)), 1e-9);
		return bridge.map((value) => value / maxAbs);
	};

	const portfolioBridge = walk("portfolio");
	const benchmarkBridge = walk("benchmark");
	const benchmarkEnd = start * (1 + benchmarkPct / 100);
	const benchmarkChange = benchmarkEnd - start;

	return Array.from({ length: config.points }, (_, index) => {
		const t = index / (config.points - 1);
		const last = index === config.points - 1;
		const value = last
			? end
			: start + change * t + amplitude * portfolioBridge[index];
		const benchmark = last
			? benchmarkEnd
			: start + benchmarkChange * t + amplitude * 0.4 * benchmarkBridge[index];
		return {
			time: now - (config.points - 1 - index) * config.stepMs,
			value,
			benchmark,
		};
	});
}
