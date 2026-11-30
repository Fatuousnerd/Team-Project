import { ArrowDownToLine, ArrowUpFromLine, Loader2 } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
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
import { fmtDateTime, fmtMoney } from "@/lib/market/format";
import { EMPTY_ACCOUNT, useMarketStore } from "@/lib/market/store";
import { cn } from "@/lib/utils";

export type CashMode = "deposit" | "withdraw";

const QUICK = [100, 500, 1_000, 5_000];

export function CashDialog({
	mode,
	onClose,
}: {
	mode: CashMode;
	onClose: () => void;
}) {
	const account = useMarketStore(
		(state) =>
			state.accounts.find((item) => item.id === state.activeAccountId) ??
			state.accounts[0] ??
			EMPTY_ACCOUNT,
	);
	const cash = useMarketStore((state) => state.cash);
	const deposit = useMarketStore((state) => state.deposit);
	const withdraw = useMarketStore((state) => state.withdraw);

	const [tab, setTab] = useState<CashMode>(mode);
	const [amount, setAmount] = useState("1000");
	const [pending, setPending] = useState(false);

	useEffect(() => {
		setTab(mode);
		setAmount("1000");
	}, [mode]);

	const recent = useMemo(
		() => cash.filter((entry) => entry.accountId === account.id).slice(0, 4),
		[cash, account.id],
	);

	const numeric = Number(amount);
	const invalid =
		!Number.isFinite(numeric) ||
		numeric <= 0 ||
		(tab === "withdraw" && numeric > account.balance);

	const submit = async () => {
		if (invalid) {
			toast.error(
				tab === "withdraw" && numeric > account.balance
					? "Withdrawal exceeds available cash."
					: "Enter an amount greater than zero.",
			);
			return;
		}
		setPending(true);
		try {
			if (tab === "deposit") {
				await deposit(numeric);
			} else {
				await withdraw(numeric);
			}
			toast.success(
				tab === "deposit" ? "Deposit complete" : "Withdrawal complete",
				{
					description: `${fmtMoney(numeric)} · ${account.name}`,
				},
			);
			onClose();
		} catch (error) {
			toast.error(tab === "deposit" ? "Deposit failed" : "Withdrawal failed", {
				description:
					error instanceof Error ? error.message : "The engine rejected it.",
			});
		} finally {
			setPending(false);
		}
	};

	return (
		<Dialog open onOpenChange={(open) => !open && onClose()}>
			<DialogContent className="sm:max-w-md">
				<DialogHeader>
					<DialogTitle>Move cash</DialogTitle>
					<DialogDescription>
						Paper cash only. Deposits and withdrawals are saved locally and
						survive restarts.
					</DialogDescription>
				</DialogHeader>

				<div className="grid grid-cols-2 gap-1 rounded-lg bg-muted p-1">
					{(
						[
							["deposit", "Deposit", ArrowDownToLine],
							["withdraw", "Withdraw", ArrowUpFromLine],
						] as const
					).map(([value, label, Icon]) => (
						<button
							key={value}
							type="button"
							onClick={() => setTab(value)}
							className={cn(
								"flex h-8 items-center justify-center gap-1.5 rounded-md text-xs font-medium transition-colors",
								tab === value
									? "bg-background text-foreground shadow-sm"
									: "text-muted-foreground hover:text-foreground",
							)}
						>
							<Icon className="size-3.5" />
							{label}
						</button>
					))}
				</div>

				<div className="flex items-end justify-between rounded-lg border border-border/70 bg-muted/25 px-3 py-2.5">
					<div className="flex flex-col gap-0.5">
						<span className="text-[10px] tracking-wide text-muted-foreground uppercase">
							Available cash
						</span>
						<span className="num text-sm font-medium">
							{fmtMoney(account.balance)}
						</span>
					</div>
					<div className="flex flex-col items-end gap-0.5">
						<span className="text-[10px] tracking-wide text-muted-foreground uppercase">
							Equity
						</span>
						<span className="num text-sm font-medium">
							{fmtMoney(account.equity)}
						</span>
					</div>
				</div>

				<div className="flex flex-col gap-1.5">
					<Label htmlFor="cash-amount">Amount</Label>
					<div className="relative">
						<span className="pointer-events-none absolute start-3 top-1/2 -translate-y-1/2 text-sm text-muted-foreground">
							$
						</span>
						<Input
							id="cash-amount"
							value={amount}
							onChange={(event) => setAmount(event.target.value)}
							inputMode="decimal"
							className="num ps-7 text-end"
						/>
					</div>
					<div className="grid grid-cols-4 gap-1.5">
						{QUICK.map((value) => (
							<button
								key={value}
								type="button"
								onClick={() => setAmount(String(value))}
								className="num h-7 rounded-md border border-border/70 text-[11px] text-muted-foreground transition-colors hover:bg-muted/50 hover:text-foreground"
							>
								{fmtMoney(value, { whole: true })}
							</button>
						))}
					</div>
					{tab === "withdraw" ? (
						<span className="text-[10px] text-muted-foreground">
							Withdrawals are limited to settled cash. Open positions do not
							count.
						</span>
					) : null}
				</div>

				{recent.length > 0 ? (
					<div className="flex flex-col gap-1">
						<span className="text-[10px] tracking-wide text-muted-foreground uppercase">
							Recent cash
						</span>
						<div className="divide-y divide-border/60 rounded-lg border border-border/70">
							{recent.map((entry) => (
								<div
									key={entry.id}
									className="flex items-center justify-between gap-3 px-3 py-1.5 text-[11px]"
								>
									<span className="capitalize text-muted-foreground">
										{entry.kind} · {fmtDateTime(entry.at)}
									</span>
									<span
										className={cn(
											"num font-medium",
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
					</div>
				) : null}

				<DialogFooter>
					<Button variant="outline" onClick={onClose} disabled={pending}>
						Cancel
					</Button>
					<Button onClick={() => void submit()} disabled={pending || invalid}>
						{pending ? <Loader2 className="size-4 animate-spin" /> : null}
						{tab === "deposit" ? "Deposit cash" : "Withdraw cash"}
					</Button>
				</DialogFooter>
			</DialogContent>
		</Dialog>
	);
}
