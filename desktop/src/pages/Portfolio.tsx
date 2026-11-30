import {
	ArrowDownToLine,
	ArrowUpFromLine,
	Banknote,
	Plus,
	TrendingUp,
	Wallet,
} from "lucide-react";
import { useState } from "react";
import { Link } from "react-router";
import { AllocationChart } from "@/components/app/allocation-chart";
import { CashDialog, type CashMode } from "@/components/app/cash-dialog";
import { Page } from "@/components/app/page";
import { PositionsTable } from "@/components/app/positions-table";
import {
	Delta,
	PageHeader,
	SectionHeader,
	StatCard,
} from "@/components/app/primitives";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader } from "@/components/ui/card";
import { portfolioStats } from "@/lib/market/derive";
import { fmtDateTime, fmtMoney } from "@/lib/market/format";
import { EMPTY_ACCOUNT, useMarketStore } from "@/lib/market/store";
import { cn } from "@/lib/utils";

export default function Portfolio() {
	const account = useMarketStore(
		(state) =>
			state.accounts.find((item) => item.id === state.activeAccountId) ??
			state.accounts[0] ??
			EMPTY_ACCOUNT,
	);
	const accounts = useMarketStore((state) => state.accounts);
	const activeAccountId = useMarketStore((state) => state.activeAccountId);
	const setActiveAccount = useMarketStore((state) => state.setActiveAccount);
	const positions = useMarketStore((state) => state.positions);
	const quotes = useMarketStore((state) => state.quotes);
	const cash = useMarketStore((state) => state.cash);
	const [cashMode, setCashMode] = useState<CashMode | null>(null);

	const stats = portfolioStats(account, positions, quotes);
	const recentCash = cash
		.filter((entry) => entry.accountId === account.id)
		.slice(0, 4);

	return (
		<Page>
			<PageHeader
				title="Portfolio"
				description={`${account.name} · ${account.kind}.`}
				actions={
					<>
						<Button
							variant="outline"
							size="sm"
							onClick={() => setCashMode("deposit")}
						>
							<ArrowDownToLine className="size-3.5" />
							Deposit
						</Button>
						<Button
							variant="outline"
							size="sm"
							onClick={() => setCashMode("withdraw")}
						>
							<ArrowUpFromLine className="size-3.5" />
							Withdraw
						</Button>
						<Button asChild size="sm">
							<Link to="/markets">
								<Plus className="size-4" />
								New order
							</Link>
						</Button>
					</>
				}
			/>

			<div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
				<StatCard
					label="Equity"
					value={fmtMoney(stats.equity, { whole: true })}
					delta={account.dayPnlPct}
					hint="today"
					icon={Wallet}
				/>
				<StatCard
					label="Unrealized P&L"
					value={fmtMoney(stats.unrealized, { signed: true, whole: true })}
					hint={`${positions.length} open positions`}
					icon={TrendingUp}
				/>
				<StatCard
					label="Exposure"
					value={fmtMoney(stats.exposure, { whole: true })}
					hint="gross notional"
					icon={Banknote}
				/>
				<StatCard
					label="Realized today"
					value={fmtMoney(account.realizedPnl, { signed: true, whole: true })}
					delta={account.dayPnlPct}
					deltaKind="percent"
					hint="closed trades"
					icon={TrendingUp}
				/>
			</div>

			<div className="grid gap-3 xl:grid-cols-3">
				<Card className="xl:col-span-2">
					<CardHeader>
						<SectionHeader
							title="Positions"
							description={`${positions.length} open · ${fmtMoney(stats.exposure, { whole: true })} gross exposure`}
							actions={
								<Button asChild variant="ghost" size="xs">
									<Link to="/orders">Order history</Link>
								</Button>
							}
						/>
					</CardHeader>
					<CardContent className="px-0">
						<PositionsTable positions={positions} quotes={quotes} />
					</CardContent>
				</Card>

				<div className="flex min-w-0 flex-col gap-3">
					<Card>
						<CardHeader>
							<SectionHeader
								title="Allocation"
								description="Gross exposure by market"
							/>
						</CardHeader>
						<CardContent>
							<AllocationChart />
						</CardContent>
					</Card>

					<Card>
						<CardHeader>
							<SectionHeader
								title="Cash"
								description="Deposits and withdrawals are saved locally"
								actions={
									<span className="num text-xs font-medium">
										{fmtMoney(account.balance)}
									</span>
								}
							/>
						</CardHeader>
						<CardContent className="flex flex-col gap-3">
							<div className="grid grid-cols-2 gap-2">
								<Button
									variant="outline"
									size="sm"
									onClick={() => setCashMode("deposit")}
								>
									<ArrowDownToLine className="size-3.5" />
									Deposit
								</Button>
								<Button
									variant="outline"
									size="sm"
									onClick={() => setCashMode("withdraw")}
								>
									<ArrowUpFromLine className="size-3.5" />
									Withdraw
								</Button>
							</div>
							{recentCash.length > 0 ? (
								<div className="divide-y divide-border/60 rounded-lg border border-border/70">
									{recentCash.map((entry) => (
										<div
											key={entry.id}
											className="flex items-center justify-between gap-2 px-3 py-1.5"
										>
											<div className="flex min-w-0 flex-col">
												<span className="truncate text-[11px] capitalize">
													{entry.kind}
												</span>
												<span className="num text-[10px] text-muted-foreground">
													{fmtDateTime(entry.at)}
												</span>
											</div>
											<span
												className={cn(
													"num text-xs font-medium",
													entry.kind === "deposit"
														? "text-positive"
														: "text-negative",
												)}
											>
												{entry.kind === "deposit" ? "+" : "-"}
												{fmtMoney(entry.amount)}
											</span>
										</div>
									))}
								</div>
							) : (
								<p className="text-[11px] text-muted-foreground">
									No cash movements yet.
								</p>
							)}
						</CardContent>
					</Card>

					<Card>
						<CardHeader>
							<SectionHeader
								title="Accounts"
								description="Choose the account used for new orders"
							/>
						</CardHeader>
						<CardContent className="flex flex-col gap-1">
							{accounts.map((item) => {
								const isActive = item.id === activeAccountId;
								return (
									<button
										key={item.id}
										type="button"
										onClick={() => setActiveAccount(item.id)}
										className={cn(
											"flex items-center justify-between gap-3 rounded-lg border px-3 py-2.5 text-left transition-colors",
											isActive
												? "border-primary/40 bg-primary/6"
												: "border-border/70 hover:bg-muted/50",
										)}
									>
										<div className="flex min-w-0 flex-col gap-0.5">
											<span className="truncate text-xs font-medium">
												{item.name}
											</span>
											<span className="truncate text-[10px] text-muted-foreground">
												{item.kind}
											</span>
										</div>
										<div className="flex shrink-0 flex-col items-end gap-0.5">
											<span className="num text-xs font-medium">
												{fmtMoney(item.equity, { whole: true })}
											</span>
											<Delta value={item.dayPnlPct} icon={false} />
										</div>
									</button>
								);
							})}
						</CardContent>
					</Card>
				</div>
			</div>

			{cashMode ? (
				<CashDialog mode={cashMode} onClose={() => setCashMode(null)} />
			) : null}
		</Page>
	);
}
