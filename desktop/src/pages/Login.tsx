import {
	ArrowRight,
	Loader2,
	LockKeyhole,
	Mail,
	ShieldCheck,
} from "lucide-react";
import { useState } from "react";
import { Navigate, useNavigate } from "react-router";
import { ThemeToggle } from "@/components/app/theme-toggle";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useMarketStore } from "@/lib/market/store";
import { cn } from "@/lib/utils";

type Mode = "signin" | "register";

export default function Login() {
	const navigate = useNavigate();
	const user = useMarketStore((state) => state.user);
	const accounts = useMarketStore((state) => state.accounts);
	const login = useMarketStore((state) => state.login);
	const register = useMarketStore((state) => state.register);

	const [mode, setMode] = useState<Mode>("signin");
	const [email, setEmail] = useState("");
	const [password, setPassword] = useState("");
	const [displayName, setDisplayName] = useState("");
	const [pending, setPending] = useState(false);
	const [error, setError] = useState<string | null>(null);

	if (user) {
		return <Navigate to={accounts.length > 0 ? "/" : "/setup"} replace />;
	}

	const submit = async (event: React.FormEvent) => {
		event.preventDefault();
		setError(null);
		setPending(true);
		try {
			if (mode === "signin") {
				await login(email.trim(), password);
			} else {
				await register({
					email: email.trim(),
					password,
					displayName: displayName.trim(),
				});
			}
			const next = useMarketStore.getState().accounts;
			navigate(next.length > 0 ? "/" : "/setup", { replace: true });
		} catch (cause) {
			setError(
				cause instanceof Error ? cause.message : "Could not complete sign in.",
			);
		} finally {
			setPending(false);
		}
	};

	const signInDemo = async () => {
		setMode("signin");
		setEmail("demo@meridian.local");
		setPassword("meridian");
		setError(null);
		setPending(true);
		try {
			await login("demo@meridian.local", "meridian");
			navigate("/", { replace: true });
		} catch (cause) {
			setError(cause instanceof Error ? cause.message : "Demo sign in failed.");
		} finally {
			setPending(false);
		}
	};

	return (
		<div className="relative flex min-h-svh flex-col bg-background">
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
				<ThemeToggle />
			</header>

			<div className="grid flex-1 items-center gap-10 px-5 pb-10 sm:px-8 lg:grid-cols-[1.1fr_0.9fr] lg:gap-16 lg:px-16">
				<section className="hidden max-w-xl flex-col gap-6 lg:flex">
					<div className="inline-flex w-fit items-center gap-2 rounded-full border border-border/80 px-3 py-1 text-[11px] text-muted-foreground">
						<ShieldCheck className="size-3.5 text-primary" />
						Local paper trading · no broker connection
					</div>
					<div className="flex flex-col gap-3">
						<h1 className="text-4xl font-semibold tracking-tight text-balance">
							A market that moves. A desk that keeps your books.
						</h1>
						<p className="max-w-md text-sm leading-relaxed text-muted-foreground">
							Sign in to trade 44 simulated instruments, watch a few automated
							strategies work, and move cash in and out of your paper account.
							Everything is stored on this machine.
						</p>
					</div>
					<div className="grid max-w-md grid-cols-3 divide-x divide-border/70 rounded-xl border border-border/70 bg-card">
						{[
							["44", "instruments"],
							["6", "strategies"],
							["24/7", "session"],
						].map(([value, label]) => (
							<div key={label} className="flex flex-col gap-1 px-4 py-3">
								<span className="num text-lg font-semibold">{value}</span>
								<span className="text-[11px] text-muted-foreground">
									{label}
								</span>
							</div>
						))}
					</div>
					<p className="text-[11px] text-muted-foreground">
						Prices are simulated. Nothing here is investment data or a real
						order.
					</p>
				</section>

				<section className="mx-auto w-full max-w-md">
					<div className="rounded-xl border border-border/80 bg-card p-5 shadow-sm sm:p-7">
						<div className="flex flex-col gap-1">
							<h2 className="text-xl font-semibold tracking-tight">
								{mode === "signin" ? "Welcome back" : "Create your desk"}
							</h2>
							<p className="text-xs text-muted-foreground">
								{mode === "signin"
									? "Sign in with your local Meridian account."
									: "Your account lives in the local Supabase database."}
							</p>
						</div>

						<div className="mt-5 grid grid-cols-2 gap-1 rounded-lg bg-muted p-1">
							{(
								[
									["signin", "Sign in"],
									["register", "Create account"],
								] as const
							).map(([value, label]) => (
								<button
									key={value}
									type="button"
									onClick={() => {
										setMode(value);
										setError(null);
									}}
									className={cn(
										"h-8 rounded-md text-xs font-medium transition-colors",
										mode === value
											? "bg-background text-foreground shadow-sm"
											: "text-muted-foreground hover:text-foreground",
									)}
								>
									{label}
								</button>
							))}
						</div>

						<form onSubmit={submit} className="mt-5 flex flex-col gap-4">
							{mode === "register" ? (
								<div className="flex flex-col gap-1.5">
									<Label htmlFor="display-name">Display name</Label>
									<Input
										id="display-name"
										value={displayName}
										onChange={(event) => setDisplayName(event.target.value)}
										placeholder="Alex Morgan"
										autoComplete="name"
										required
									/>
								</div>
							) : null}

							<div className="flex flex-col gap-1.5">
								<Label htmlFor="email">Email</Label>
								<div className="relative">
									<Mail className="pointer-events-none absolute start-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
									<Input
										id="email"
										type="email"
										value={email}
										onChange={(event) => setEmail(event.target.value)}
										placeholder="you@example.com"
										autoComplete="email"
										className="ps-8"
										required
									/>
								</div>
							</div>

							<div className="flex flex-col gap-1.5">
								<Label htmlFor="password">Password</Label>
								<div className="relative">
									<LockKeyhole className="pointer-events-none absolute start-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
									<Input
										id="password"
										type="password"
										value={password}
										onChange={(event) => setPassword(event.target.value)}
										placeholder={
											mode === "register" ? "At least 8 characters" : "••••••••"
										}
										autoComplete={
											mode === "register" ? "new-password" : "current-password"
										}
										className="ps-8"
										required
									/>
								</div>
							</div>

							{error ? (
								<p className="rounded-md border border-negative/30 bg-negative/8 px-3 py-2 text-[11px] text-negative">
									{error}
								</p>
							) : null}

							<Button type="submit" size="lg" disabled={pending}>
								{pending ? <Loader2 className="size-4 animate-spin" /> : null}
								{mode === "signin" ? "Sign in" : "Create account"}
								{!pending ? <ArrowRight className="size-4" /> : null}
							</Button>
						</form>

						<div className="mt-5 rounded-lg border border-border/70 bg-muted/30 p-3">
							<div className="flex items-center justify-between gap-3">
								<div className="flex flex-col gap-0.5">
									<span className="text-[11px] font-medium">Demo desk</span>
									<span className="num text-[10px] text-muted-foreground">
										demo@meridian.local · meridian
									</span>
								</div>
								<Button
									type="button"
									variant="outline"
									size="sm"
									onClick={() => void signInDemo()}
									disabled={pending}
								>
									Use demo
								</Button>
							</div>
						</div>
					</div>
					<p className="mt-4 text-center text-[10px] leading-relaxed text-muted-foreground">
						Paper accounts only. Sessions and balances persist in the local
						Supabase database.
					</p>
				</section>
			</div>
		</div>
	);
}
