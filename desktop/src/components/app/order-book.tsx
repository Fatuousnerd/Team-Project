import { useEffect, useMemo, useState } from "react";
import { fetchOrderBook } from "@/lib/market/api";
import { fmtPrice, fmtQty, fmtTime } from "@/lib/market/format";
import { useMarketStore } from "@/lib/market/store";
import type { OrderBookSnapshot, Quote } from "@/lib/market/types";
import { cn } from "@/lib/utils";

export function OrderBook({ quote }: { quote: Quote }) {
	const [snapshot, setSnapshot] = useState<OrderBookSnapshot | null>(null);
	const [failed, setFailed] = useState(false);

	useEffect(() => {
		let alive = true;
		const load = async () => {
			try {
				const book = await fetchOrderBook(quote.symbol);
				if (alive) {
					setSnapshot(book);
					setFailed(false);
				}
			} catch {
				if (alive) setFailed(true);
			}
		};
		void load();
		const id = window.setInterval(load, 1_500);
		return () => {
			alive = false;
			window.clearInterval(id);
		};
	}, [quote.symbol]);

	const { asks, bids, max, spread } = useMemo(() => {
		const rawBids = snapshot?.bids ?? [];
		const rawAsks = snapshot?.asks ?? [];
		const fallbackBids =
			rawBids.length > 0 ? rawBids : [{ price: quote.bid, quantity: 0 }];
		const fallbackAsks =
			rawAsks.length > 0 ? rawAsks : [{ price: quote.ask, quantity: 0 }];
		const levels = [...fallbackBids, ...fallbackAsks];
		return {
			bids: fallbackBids,
			asks: [...fallbackAsks].reverse(),
			max: Math.max(1, ...levels.map((level) => level.quantity)),
			spread: quote.ask - quote.bid,
		};
	}, [snapshot, quote.ask, quote.bid]);

	return (
		<div className="flex flex-col">
			<div className="grid grid-cols-3 px-4 pb-2 text-[10px] tracking-wide text-muted-foreground uppercase">
				<span>Price</span>
				<span className="text-end">Size</span>
				<span className="text-end">Total</span>
			</div>

			<div className="flex flex-col">
				{asks.map((level) => (
					<div
						key={`ask-${level.price}`}
						className="relative grid h-6 grid-cols-3 items-center px-4 text-xs"
					>
						<span
							className="absolute inset-y-0 end-0 bg-negative/8"
							style={{ width: `${(level.quantity / max) * 100}%` }}
						/>
						<span className="num relative text-negative">
							{fmtPrice(level.price, quote.market)}
						</span>
						<span className="num relative text-end text-muted-foreground">
							{fmtQty(level.quantity)}
						</span>
						<span className="num relative text-end text-muted-foreground/70">
							{fmtQty(level.price * level.quantity)}
						</span>
					</div>
				))}
			</div>

			<div className="my-1 flex items-center justify-between border-y border-border/70 px-4 py-1.5">
				<span className="text-[10px] tracking-wide text-muted-foreground uppercase">
					Spread
				</span>
				<span className="num text-xs font-medium">
					{fmtPrice(spread, quote.market)}
				</span>
			</div>

			<div className="flex flex-col">
				{bids.map((level) => (
					<div
						key={`bid-${level.price}`}
						className="relative grid h-6 grid-cols-3 items-center px-4 text-xs"
					>
						<span
							className="absolute inset-y-0 end-0 bg-primary/8"
							style={{ width: `${(level.quantity / max) * 100}%` }}
						/>
						<span className="num relative text-positive">
							{fmtPrice(level.price, quote.market)}
						</span>
						<span className="num relative text-end text-muted-foreground">
							{fmtQty(level.quantity)}
						</span>
						<span className="num relative text-end text-muted-foreground/70">
							{fmtQty(level.price * level.quantity)}
						</span>
					</div>
				))}
			</div>

			{failed && snapshot === null ? (
				<p className="px-4 pt-2 text-[10px] text-muted-foreground">
					Depth unavailable
				</p>
			) : null}
		</div>
	);
}

function syntheticTape(quote: Quote) {
	const now = Date.now();
	return Array.from({ length: 9 }, (_, index) => {
		const offset =
			Math.sin((quote.price + index) * (index + 1)) * quote.price * 0.0004;
		const buy = Math.sin((quote.price + index) * 2.3) > 0;
		return {
			id: `${quote.symbol}-syn-${index}`,
			price: quote.price + offset,
			size: Math.abs(Math.sin((quote.price + index) * 3.1)) * 240 + 2,
			buy,
			at: now - index * 3_200,
		};
	});
}

export function RecentTrades({ quote }: { quote: Quote }) {
	const allTrades = useMarketStore((state) => state.trades);
	const prints = useMemo(
		() =>
			allTrades.filter((trade) => trade.symbol === quote.symbol).slice(0, 9),
		[allTrades, quote.symbol],
	);
	const synthetic = useMemo(() => syntheticTape(quote), [quote]);

	const rows =
		prints.length > 0
			? prints.map((trade) => ({
					id: trade.id,
					price: trade.price,
					size: trade.quantity,
					buy: trade.side === "Buy",
					at: trade.at,
				}))
			: synthetic;

	return (
		<div className="flex flex-col">
			<div className="grid grid-cols-3 px-4 pb-2 text-[10px] tracking-wide text-muted-foreground uppercase">
				<span>Price</span>
				<span className="text-end">Size</span>
				<span className="text-end">Time</span>
			</div>
			{rows.map((trade) => (
				<div
					key={trade.id}
					className="grid h-7 grid-cols-3 items-center px-4 text-xs"
				>
					<span
						className={cn("num", trade.buy ? "text-positive" : "text-negative")}
					>
						{fmtPrice(trade.price, quote.market)}
					</span>
					<span className="num text-end text-muted-foreground">
						{fmtQty(Number(trade.size.toFixed(4)))}
					</span>
					<span className="num text-end text-muted-foreground/70">
						{fmtTime(trade.at)}
					</span>
				</div>
			))}
			{prints.length === 0 ? (
				<p className="px-4 pt-1 text-[10px] text-muted-foreground">
					Showing indicative prints until the next trade.
				</p>
			) : null}
		</div>
	);
}
