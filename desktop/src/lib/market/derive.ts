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
	let holdings = 0;
	let exposure = 0;

	for (const position of positions) {
		const stats = positionStats(position, quotes[position.symbol]);
		unrealized += stats.pnl;
		// Equity is cash plus the signed market value of open positions. Adding
		// only unrealized P&L would ignore the cost already spent on the position.
		holdings += stats.value * (position.side === "Long" ? 1 : -1);
		exposure += Math.abs(stats.value);
	}

	const equity = account.balance + holdings;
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
	{
		points: number;
		stepMs: number;
		amplitudePct: number;
		eventChance: number;
		jumpChance: number;
		benchmarkScale: number;
	}
> = {
	"1D": {
		points: 78,
		stepMs: 15 * 60_000,
		amplitudePct: 0.0018,
		eventChance: 0.62,
		jumpChance: 0.035,
		benchmarkScale: 1,
	},
	"1W": {
		points: 84,
		stepMs: 2 * 60 * 60_000,
		amplitudePct: 0.005,
		eventChance: 0.55,
		jumpChance: 0.04,
		benchmarkScale: 2.2,
	},
	"1M": {
		points: 90,
		stepMs: 8 * 60 * 60_000,
		amplitudePct: 0.011,
		eventChance: 0.5,
		jumpChance: 0.045,
		benchmarkScale: 4.6,
	},
	"1Y": {
		points: 120,
		stepMs: 3 * 24 * 60 * 60_000,
		amplitudePct: 0.026,
		eventChance: 0.45,
		jumpChance: 0.05,
		benchmarkScale: 12,
	},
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
 * Build a normalised shape that behaves like a trading record rather than a
 * smooth random walk: equity only moves when a trade lands (flat plateaus),
 * changes cluster into high/low volatility regimes, and occasionally jumps on
 * a large fill. Returns values roughly in [-1, 1] with zero at both ends.
 */
function tradeShape(
	seed: string,
	config: (typeof CURVE_CONFIG)[EquityRange],
): number[] {
	const values: number[] = [];
	let level = 0;
	let momentum = 0;
	let regimeLeft = 0;
	let regimeDrift = 0;
	let regimeVol = 1;

	for (let index = 0; index < config.points; index += 1) {
		if (regimeLeft <= 0) {
			regimeLeft = 4 + Math.floor(hashUnit(seed, index * 7 + 1) * 12);
			regimeDrift = (hashUnit(seed, index * 7 + 2) - 0.45) * 0.35;
			regimeVol = 0.55 + hashUnit(seed, index * 7 + 3) * 1.1;
		}
		regimeLeft -= 1;

		const shock = (hashUnit(seed, index * 5 + 1) - 0.5) * 2;
		const jump =
			hashUnit(seed, index * 5 + 2) < config.jumpChance
				? (hashUnit(seed, index * 5 + 3) - 0.5) * 5
				: 0;
		const active = hashUnit(seed, index * 5 + 4) < config.eventChance;

		momentum = momentum * 0.55 + shock * 0.45;
		if (active) {
			level += regimeDrift + (shock + jump) * regimeVol + momentum * 0.25;
			level *= 0.985; // weak pull toward the starting level
		}
		values.push(level);
	}

	values[0] = 0;
	const last = values[values.length - 1] || 0;
	const bridged = values.map(
		(value, index) => value - (index / (values.length - 1)) * last,
	);
	const maxAbs = Math.max(...bridged.map((value) => Math.abs(value)), 1e-9);
	return bridged.map((value) => value / maxAbs);
}

/**
 * A deterministic equity curve anchored to the account's real equity and P&L
 * baseline. Inside those endpoints the path is modelled: plateaus between
 * fills, volatility clustering, and occasional gaps. The final point is the
 * live account value.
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
	const amplitude = Math.max(Math.abs(change), end * config.amplitudePct);
	const seed = `${range}:${account.id}`;

	const portfolioShape = tradeShape(`${seed}:portfolio`, config);
	const benchmarkShape = tradeShape(`${seed}:benchmark`, {
		...config,
		eventChance: 1,
		jumpChance: 0,
	});

	const marketPct = Math.max(
		-60,
		Math.min(60, benchmarkPct * config.benchmarkScale),
	);
	const benchmarkEnd = Math.max(1, start * (1 + marketPct / 100));
	const benchmarkChange = benchmarkEnd - start;

	return Array.from({ length: config.points }, (_, index) => {
		const t = index / (config.points - 1);
		const last = index === config.points - 1;
		const value = last
			? end
			: Math.max(1, start + change * t + amplitude * portfolioShape[index]);
		const benchmark = last
			? benchmarkEnd
			: Math.max(
					1,
					start +
						benchmarkChange * t +
						amplitude * 0.45 * benchmarkShape[index],
				);
		return {
			time: now - (config.points - 1 - index) * config.stepMs,
			value,
			benchmark,
		};
	});
}
