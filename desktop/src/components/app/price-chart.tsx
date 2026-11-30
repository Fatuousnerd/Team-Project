import { useEffect, useMemo, useState } from "react";
import {
	Bar,
	CartesianGrid,
	ComposedChart,
	ResponsiveContainer,
	Tooltip,
	XAxis,
	YAxis,
} from "recharts";
import { fetchCandles } from "@/lib/market/api";
import { fmtDateTime, fmtPrice, fmtQty } from "@/lib/market/format";
import type { Candle, MarketType, Timeframe } from "@/lib/market/types";

const AXIS_TICK = { fill: "var(--muted-foreground)", fontSize: 11 };

interface CandleRow extends Candle {
	wick: [number, number];
	rise: boolean;
}

/**
 * Recharts range bar gives us the high-low box. Draw a wick and a body inside
 * it, deriving the open/close positions from the box's price span.
 */
function CandleShape({
	x = 0,
	y = 0,
	width = 1,
	height = 1,
	payload,
}: {
	x?: number;
	y?: number;
	width?: number;
	height?: number;
	payload?: CandleRow;
}) {
	if (!payload) return null;
	const span = Math.max(payload.high - payload.low, 1e-9);
	const ratio = (value: number) => (payload.high - value) / span;
	const openY = y + ratio(payload.open) * height;
	const closeY = y + ratio(payload.close) * height;
	const bodyTop = Math.min(openY, closeY);
	const bodyHeight = Math.max(Math.abs(closeY - openY), 1);
	const bodyWidth = Math.max(4, Math.min(9, width * 0.9));
	const center = x + width / 2;
	const color = payload.rise ? "var(--positive)" : "var(--negative)";

	return (
		<g>
			<line
				x1={center}
				x2={center}
				y1={y}
				y2={y + height}
				stroke={color}
				strokeWidth={1}
				opacity={0.8}
			/>
			<rect
				x={center - bodyWidth / 2}
				y={bodyTop}
				width={bodyWidth}
				height={bodyHeight}
				fill={color}
				rx={0.5}
			/>
		</g>
	);
}

function CandleTooltip({
	active,
	payload,
	market,
}: {
	active?: boolean;
	payload?: Array<{ payload?: CandleRow }>;
	market: MarketType;
}) {
	const candle = payload?.[0]?.payload;
	if (!active || !candle) return null;
	return (
		<div className="rounded-lg border bg-popover px-3 py-2 text-[11px] text-popover-foreground shadow-lg">
			<div className="mb-1 text-muted-foreground">
				{fmtDateTime(candle.time)}
			</div>
			<div className="grid grid-cols-2 gap-x-4 gap-y-0.5">
				<span className="text-muted-foreground">Open</span>
				<span className="num text-end">{fmtPrice(candle.open, market)}</span>
				<span className="text-muted-foreground">High</span>
				<span className="num text-end">{fmtPrice(candle.high, market)}</span>
				<span className="text-muted-foreground">Low</span>
				<span className="num text-end">{fmtPrice(candle.low, market)}</span>
				<span className="text-muted-foreground">Close</span>
				<span className="num text-end">{fmtPrice(candle.close, market)}</span>
				<span className="text-muted-foreground">Volume</span>
				<span className="num text-end">{fmtQty(candle.volume)}</span>
			</div>
		</div>
	);
}

export function PriceChart({
	symbol,
	market,
	timeframe,
}: {
	symbol: string;
	market: MarketType;
	timeframe: Timeframe;
}) {
	const [data, setData] = useState<Candle[]>([]);
	const [failed, setFailed] = useState(false);

	useEffect(() => {
		let alive = true;
		const load = async () => {
			try {
				const rows = await fetchCandles(symbol, timeframe, 160);
				if (alive) {
					setData(rows);
					setFailed(false);
				}
			} catch {
				if (alive) setFailed(true);
			}
		};
		void load();
		const id = window.setInterval(load, 5_000);
		return () => {
			alive = false;
			window.clearInterval(id);
		};
	}, [symbol, timeframe]);

	const rows = useMemo<CandleRow[]>(
		() =>
			data.map((candle) => ({
				...candle,
				wick: [candle.low, candle.high],
				rise: candle.close >= candle.open,
			})),
		[data],
	);

	const { priceMin, priceMax, volumeMax } = useMemo(() => {
		if (rows.length === 0) {
			return { priceMin: 0, priceMax: 1, volumeMax: 1 };
		}
		let low = Number.POSITIVE_INFINITY;
		let high = Number.NEGATIVE_INFINITY;
		let volume = 0;
		for (const row of rows) {
			low = Math.min(low, row.low);
			high = Math.max(high, row.high);
			volume = Math.max(volume, row.volume);
		}
		const pad = Math.max((high - low) * 0.06, high * 0.0002);
		return {
			priceMin: low - pad,
			priceMax: high + pad,
			volumeMax: Math.max(volume, 1),
		};
	}, [rows]);

	const tickFormatter = (value: number) =>
		timeframe === "1d"
			? new Intl.DateTimeFormat("en-US", {
					month: "short",
					day: "numeric",
				}).format(value)
			: new Intl.DateTimeFormat("en-US", {
					hour: "2-digit",
					minute: "2-digit",
					hour12: false,
				}).format(value);

	if (data.length === 0) {
		return (
			<div className="flex h-[320px] items-center justify-center text-xs text-muted-foreground">
				{failed ? "Price history unavailable" : "Loading price history…"}
			</div>
		);
	}

	return (
		<div className="h-[320px] w-full">
			<ResponsiveContainer width="100%" height="100%">
				<ComposedChart
					data={rows}
					margin={{ top: 8, right: 4, left: 4, bottom: 0 }}
					barCategoryGap="18%"
				>
					<CartesianGrid
						vertical={false}
						stroke="var(--border)"
						strokeDasharray="3 3"
					/>
					<XAxis
						dataKey="time"
						axisLine={false}
						tickLine={false}
						minTickGap={48}
						tick={AXIS_TICK}
						tickFormatter={tickFormatter}
					/>
					<YAxis
						yAxisId="price"
						orientation="right"
						axisLine={false}
						tickLine={false}
						width={68}
						tick={AXIS_TICK}
						domain={[priceMin, priceMax]}
						tickFormatter={(value) => fmtPrice(Number(value), market)}
					/>
					<YAxis yAxisId="volume" hide domain={[0, volumeMax * 4.4]} />
					<Tooltip
						cursor={{ stroke: "var(--border)" }}
						content={<CandleTooltip market={market} />}
					/>
					<Bar
						yAxisId="volume"
						dataKey="volume"
						fill="var(--muted-foreground)"
						opacity={0.16}
						isAnimationActive={false}
					/>
					<Bar
						yAxisId="price"
						dataKey="wick"
						barSize={5}
						shape={<CandleShape />}
						isAnimationActive={false}
					/>
				</ComposedChart>
			</ResponsiveContainer>
		</div>
	);
}
