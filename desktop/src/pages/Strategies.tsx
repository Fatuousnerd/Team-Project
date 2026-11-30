import {
	Bot,
	ChevronRight,
	Gauge,
	ListOrdered,
	Pause,
	Play,
	Plus,
} from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { Page } from "@/components/app/page";
import {
	Delta,
	PageHeader,
	SectionHeader,
	Sparkline,
	StatCard,
} from "@/components/app/primitives";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
	Card,
	CardContent,
	CardFooter,
	CardHeader,
	CardTitle,
} from "@/components/ui/card";
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogFooter,
	DialogHeader,
	DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import { strategyStats } from "@/lib/market/derive";
import { fmtMoney } from "@/lib/market/format";
import { useMarketStore } from "@/lib/market/store";
import type { BotStrategy, MarketType, Strategy } from "@/lib/market/types";
import { cn } from "@/lib/utils";

const MARKETS: MarketType[] = ["Stocks", "Forex", "Crypto"];
const RISKS: Array<Strategy["risk"]> = ["Low", "Medium", "High"];

const STRATEGIES: Array<{ value: BotStrategy; label: string }> = [
	{ value: "momentum", label: "Momentum" },
	{ value: "mean_reversion", label: "Mean reversion" },
	{ value: "breakout", label: "Breakout" },
	{ value: "noise", label: "Noise / scalper" },
	{ value: "quoter", label: "Market maker" },
];

function strategyLabel(strategy: BotStrategy) {
	return (
		STRATEGIES.find((option) => option.value === strategy)?.label ??
		strategy.replace("_", " ")
	);
}

function StrategyCard({ strategy }: { strategy: Strategy }) {
	const toggleStrategy = useMarketStore((state) => state.toggleStrategy);
	const [pending, setPending] = useState(false);
	const running = strategy.status === "running";
	const positive = strategy.pnl >= 0;

	const toggle = async () => {
		setPending(true);
		try {
			await toggleStrategy(strategy.id);
		} catch (error) {
			toast.error("Could not update the strategy", {
				description: error instanceof Error ? error.message : undefined,
			});
		} finally {
			setPending(false);
		}
	};

	return (
		<Card className="gap-0">
			<CardHeader className="gap-2">
				<div className="flex items-start justify-between gap-2">
					<div className="flex flex-col gap-1">
						<div className="flex flex-wrap items-center gap-2">
							<CardTitle className="text-sm">{strategy.name}</CardTitle>
							<Badge
								variant="outline"
								className={cn(
									"h-5 px-1.5 text-[10px] font-medium",
									running
										? "border-primary/30 bg-primary/10 text-primary"
										: "border-border bg-muted text-muted-foreground",
								)}
							>
								<span
									className={cn(
										"me-1 size-1.5 rounded-full",
										running ? "bg-primary" : "bg-muted-foreground/60",
									)}
								/>
								{running ? "Running" : "Paused"}
							</Badge>
						</div>
						<div className="flex flex-wrap items-center gap-1.5 text-[11px] text-muted-foreground">
							<span>{strategyLabel(strategy.strategy)}</span>
							<span>·</span>
							<span>{strategy.market}</span>
							<span>·</span>
							<span>{strategy.risk} risk</span>
							<span>·</span>
							<span className="num">
								{Math.round(strategy.cadenceMs / 1000)}s cadence
							</span>
						</div>
					</div>
					<Button
						variant="outline"
						size="icon-sm"
						onClick={() => void toggle()}
						disabled={pending}
						aria-label={running ? "Pause strategy" : "Start strategy"}
					>
						{running ? (
							<Pause className="size-3.5" />
						) : (
							<Play className="size-3.5" />
						)}
					</Button>
				</div>
				<p className="text-xs leading-relaxed text-muted-foreground">
					{strategy.description}
				</p>
			</CardHeader>

			<CardContent className="flex flex-col gap-4 pt-4">
				<div className="flex items-end justify-between gap-3">
					<div className="flex flex-col gap-0.5">
						<span className="text-[10px] tracking-wide text-muted-foreground uppercase">
							Net P&amp;L
						</span>
						<span
							className={cn(
								"num text-lg font-semibold",
								positive ? "text-positive" : "text-negative",
							)}
						>
							{fmtMoney(strategy.pnl, { signed: true })}
						</span>
						<Delta value={strategy.pnlPct} />
					</div>
					<Sparkline
						data={strategy.spark}
						className={cn(
							"h-10 w-28",
							positive ? "text-positive" : "text-negative",
						)}
					/>
				</div>

				<div className="grid grid-cols-3 divide-x divide-border/70 rounded-lg border border-border/70">
					{[
						{ label: "Win rate", value: `${strategy.winRate.toFixed(1)}%` },
						{ label: "Trades", value: strategy.trades.toLocaleString() },
						{ label: "Max DD", value: `${strategy.maxDrawdown.toFixed(1)}%` },
					].map((metric) => (
						<div key={metric.label} className="flex flex-col gap-0.5 px-3 py-2">
							<span className="text-[10px] text-muted-foreground">
								{metric.label}
							</span>
							<span className="num text-xs font-medium">{metric.value}</span>
						</div>
					))}
				</div>

				<div className="flex flex-wrap gap-1">
					{strategy.symbols.map((symbol) => (
						<span
							key={symbol}
							className="num rounded-md border border-border/70 px-1.5 py-0.5 text-[10px] text-muted-foreground"
						>
							{symbol}
						</span>
					))}
				</div>
			</CardContent>

			<CardFooter className="justify-between gap-3 py-2.5">
				<span className="truncate text-[10px] text-muted-foreground">
					{strategy.lastAction}
				</span>
				<Button
					variant="ghost"
					size="xs"
					onClick={() =>
						toast.info(strategy.name, {
							description: strategy.lastAction,
						})
					}
				>
					Latest
					<ChevronRight className="size-3" />
				</Button>
			</CardFooter>
		</Card>
	);
}

export default function Strategies() {
	const strategies = useMarketStore((state) => state.strategies);
	const addStrategy = useMarketStore((state) => state.addStrategy);
	const stats = strategyStats(strategies);

	const [open, setOpen] = useState(false);
	const [name, setName] = useState("");
	const [strategy, setStrategy] = useState<BotStrategy>("momentum");
	const [market, setMarket] = useState<MarketType>("Crypto");
	const [risk, setRisk] = useState<Strategy["risk"]>("Medium");
	const [pending, setPending] = useState(false);

	const create = async () => {
		if (name.trim().length === 0) {
			toast.error("Give the strategy a name.");
			return;
		}
		setPending(true);
		try {
			await addStrategy({ name: name.trim(), strategy, market, risk });
			toast.success("Strategy created", {
				description: `${name.trim()} · ${strategyLabel(strategy)} · ${market}. Start it from the card.`,
			});
			setName("");
			setOpen(false);
		} catch (error) {
			toast.error("Could not create the strategy", {
				description: error instanceof Error ? error.message : undefined,
			});
		} finally {
			setPending(false);
		}
	};

	return (
		<Page>
			<PageHeader
				title="Strategies"
				description="Automated paper strategies running against the desk engine."
				actions={
					<Button size="sm" onClick={() => setOpen(true)}>
						<Plus className="size-4" />
						New strategy
					</Button>
				}
			/>

			<div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
				<StatCard
					label="Running"
					value={stats.running}
					hint={`${stats.paused} paused`}
					icon={Play}
				/>
				<StatCard
					label="Strategy P&L"
					value={fmtMoney(stats.pnl, { signed: true, whole: true })}
					hint="all time"
					icon={Bot}
				/>
				<StatCard
					label="Win rate"
					value={`${stats.winRate.toFixed(1)}%`}
					hint="trade-weighted"
					icon={Gauge}
				/>
				<StatCard
					label="Trades"
					value={stats.trades.toLocaleString()}
					hint="since inception"
					icon={ListOrdered}
				/>
			</div>

			<div className="grid gap-3 lg:grid-cols-2">
				{strategies.map((item) => (
					<StrategyCard key={item.id} strategy={item} />
				))}
			</div>

			<Card>
				<CardHeader>
					<SectionHeader
						title="Execution engine"
						description="Every strategy trades its own funded paper sleeve."
						actions={<Badge variant="secondary">Paper</Badge>}
					/>
				</CardHeader>
				<CardContent className="text-xs leading-relaxed text-muted-foreground">
					Signals are evaluated on one-minute candles. Fills, positions, and
					equity update in the same feed that drives the rest of the terminal.
				</CardContent>
			</Card>

			<Dialog open={open} onOpenChange={setOpen}>
				<DialogContent className="sm:max-w-md">
					<DialogHeader>
						<DialogTitle>New strategy</DialogTitle>
						<DialogDescription>
							New strategies start paused so you can review the setup before
							going live.
						</DialogDescription>
					</DialogHeader>

					<div className="flex flex-col gap-3">
						<div className="flex flex-col gap-1.5">
							<Label htmlFor="strategy-name">Name</Label>
							<Input
								id="strategy-name"
								value={name}
								onChange={(event) => setName(event.target.value)}
								placeholder="e.g. Opening range breakout"
							/>
						</div>

						<div className="flex flex-col gap-1.5">
							<Label>Strategy</Label>
							<Select
								value={strategy}
								onValueChange={(value) => setStrategy(value as BotStrategy)}
							>
								<SelectTrigger className="w-full">
									<SelectValue />
								</SelectTrigger>
								<SelectContent>
									{STRATEGIES.map((option) => (
										<SelectItem key={option.value} value={option.value}>
											{option.label}
										</SelectItem>
									))}
								</SelectContent>
							</Select>
						</div>

						<div className="grid grid-cols-2 gap-3">
							<div className="flex flex-col gap-1.5">
								<Label>Market</Label>
								<Select
									value={market}
									onValueChange={(value) => setMarket(value as MarketType)}
								>
									<SelectTrigger className="w-full">
										<SelectValue />
									</SelectTrigger>
									<SelectContent>
										{MARKETS.map((option) => (
											<SelectItem key={option} value={option}>
												{option}
											</SelectItem>
										))}
									</SelectContent>
								</Select>
							</div>

							<div className="flex flex-col gap-1.5">
								<Label>Risk</Label>
								<Select
									value={risk}
									onValueChange={(value) => setRisk(value as Strategy["risk"])}
								>
									<SelectTrigger className="w-full">
										<SelectValue />
									</SelectTrigger>
									<SelectContent>
										{RISKS.map((option) => (
											<SelectItem key={option} value={option}>
												{option}
											</SelectItem>
										))}
									</SelectContent>
								</Select>
							</div>
						</div>
					</div>

					<DialogFooter>
						<Button variant="outline" onClick={() => setOpen(false)}>
							Cancel
						</Button>
						<Button onClick={() => void create()} disabled={pending}>
							Create strategy
						</Button>
					</DialogFooter>
				</DialogContent>
			</Dialog>
		</Page>
	);
}
