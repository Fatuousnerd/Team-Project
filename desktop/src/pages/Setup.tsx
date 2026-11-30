import { ArrowRight, Loader2, LogOut, Wallet } from "lucide-react";
import { useState } from "react";
import { Navigate, useNavigate } from "react-router";
import { ThemeToggle } from "@/components/app/theme-toggle";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { fmtMoney } from "@/lib/market/format";
import { useMarketStore } from "@/lib/market/store";
import { cn } from "@/lib/utils";

const BALANCES = [10_000, 25_000, 50_000, 100_000, 250_000, 500_000];

export default function Setup() {
	const navigate = useNavigate();
	const user = useMarketStore((state) => state.user);
	const accounts = useMarketStore((state) => state.accounts);
	const setupAccount = useMarketStore((state) => state.setupAccount);
	const logout = useMarketStore((state) => state.logout);

	const [name, setName] = useState("Paper · Main");
	const [balance, setBalance] = useState("100000");
	const [kind, setKind] = useState("Paper trading");
	const [pending, setPending] = useState(false);
	const [error, setError] = useState<string | null>(null);

	if (!user) return <Navigate to="/login" replace />;

	const submit = async (event: React.FormEvent) => {
		event.preventDefault();
		setError(null);
		setPending(true);
		try {
			await setupAccount({
				name: name.trim(),
				startingBalance: Number(balance),
				kind,
			});
			navigate("/", { replace: true });
		} catch (cause) {
			setError(
				cause instanceof Error
					? cause.message
					: "Could not create the account.",
			);
		} finally {
			setPending(false);
		}
	};

	return (
		<div className="flex min-h-svh flex-col bg-background">
			<header className="flex items-center justify-between px-5 py-4 sm:px-8">
				<div className="flex items-center gap-2.5">
					<div className="flex size-9 items-center justify-center rounded-lg bg-primary text-primary-foreground">
						<span className="num text-sm font-semibold">M</span>
					</div>
					<div className="flex flex-col leading-tight">
						<span className="text-sm font-semibold tracking-tight">
							Meridian
						</span>
						<span className="text-[10px] tracking-[0.16em] text-muted-foreground uppercase">
							Trading terminal
						</span>
					</div>
				</div>
				<div className="flex items-center gap-1">
					<ThemeToggle />
					<Button
						variant="ghost"
						size="sm"
						onClick={() => void logout().then(() => navigate("/login"))}
					>
						<LogOut className="size-3.5" />
						Sign out
					</Button>
				</div>
			</header>

			<div className="flex flex-1 items-start justify-center px-5 pb-12 sm:px-8">
				<div className="mt-6 w-full max-w-2xl sm:mt-12">
					<div className="mb-6 flex flex-col gap-2 text-center">
						<span className="mx-auto flex size-10 items-center justify-center rounded-lg border border-primary/30 bg-primary/10 text-primary">
							<Wallet className="size-5" />
						</span>
						<h1 className="text-2xl font-semibold tracking-tight">
							{accounts.length > 0
								? "Add another account"
								: "Set up your paper account"}
						</h1>
						<p className="mx-auto max-w-md text-xs leading-relaxed text-muted-foreground">
							Welcome, {user.displayName}. Choose the cash balance you want to
							start with. You can deposit or withdraw later from the portfolio
							page.
						</p>
					</div>

					<form
						onSubmit={submit}
						className="mx-auto flex w-full max-w-md flex-col gap-5 rounded-xl border border-border/80 bg-card p-5 sm:p-6"
					>
						<div className="flex flex-col gap-1.5">
							<Label htmlFor="account-name">Account name</Label>
							<Input
								id="account-name"
								value={name}
								onChange={(event) => setName(event.target.value)}
								placeholder="Paper · Main"
								maxLength={40}
								required
							/>
							<span className="text-[10px] text-muted-foreground">
								Shown in the account switcher and on every order.
							</span>
						</div>

						<div className="flex flex-col gap-1.5">
							<Label>Account type</Label>
							<div className="grid grid-cols-2 gap-2">
								{[
									{
										value: "Paper trading",
										title: "Paper",
										detail: "Cash account for manual trading",
									},
									{
										value: "Margin account",
										title: "Margin",
										detail: "2× buying power, same paper fills",
									},
								].map((option) => (
									<button
										key={option.value}
										type="button"
										onClick={() => setKind(option.value)}
										className={cn(
											"flex flex-col gap-0.5 rounded-lg border p-2.5 text-left transition-colors",
											kind === option.value
												? "border-primary/40 bg-primary/5"
												: "border-border/70 hover:bg-muted/40",
										)}
									>
										<span className="text-xs font-medium">{option.title}</span>
										<span className="text-[10px] leading-snug text-muted-foreground">
											{option.detail}
										</span>
									</button>
								))}
							</div>
						</div>

						<div className="flex flex-col gap-1.5">
							<Label>Starting cash</Label>
							<div className="grid grid-cols-3 gap-1.5">
								{BALANCES.map((value) => (
									<button
										key={value}
										type="button"
										onClick={() => setBalance(String(value))}
										className={cn(
											"num h-9 rounded-md border text-xs font-medium transition-colors",
											balance === String(value)
												? "border-primary/40 bg-primary/10 text-primary"
												: "border-border/70 text-muted-foreground hover:bg-muted/40",
										)}
									>
										{fmtMoney(value, { whole: true })}
									</button>
								))}
							</div>
						</div>

						{error ? (
							<p className="rounded-md border border-negative/30 bg-negative/8 px-3 py-2 text-[11px] text-negative">
								{error}
							</p>
						) : null}

						<Button type="submit" size="lg" disabled={pending}>
							{pending ? <Loader2 className="size-4 animate-spin" /> : null}
							Open account
							{!pending ? <ArrowRight className="size-4" /> : null}
						</Button>
					</form>

					<p className="mt-4 text-center text-[10px] text-muted-foreground">
						The account, its cash, and every fill are stored locally and
						restored when the engine restarts.
					</p>
				</div>
			</div>
		</div>
	);
}
