import { LogOut, Settings, UserRound, Wallet } from "lucide-react";
import { useNavigate } from "react-router";
import { Button } from "@/components/ui/button";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuLabel,
	DropdownMenuSeparator,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { initials } from "@/lib/market/format";
import { useMarketStore } from "@/lib/market/store";

export function UserMenu() {
	const user = useMarketStore((state) => state.user);
	const logout = useMarketStore((state) => state.logout);
	const navigate = useNavigate();

	if (!user) return null;

	const signOut = async () => {
		await logout();
		navigate("/login", { replace: true });
	};

	return (
		<DropdownMenu>
			<DropdownMenuTrigger asChild>
				<Button
					variant="ghost"
					size="icon"
					className="rounded-full"
					aria-label="Account menu"
				>
					<span className="flex size-7 items-center justify-center rounded-full border border-border/80 bg-secondary text-[10px] font-semibold text-secondary-foreground">
						{initials(user.displayName)}
					</span>
				</Button>
			</DropdownMenuTrigger>
			<DropdownMenuContent align="end" className="w-60">
				<DropdownMenuLabel className="flex flex-col gap-0.5 py-2">
					<span className="text-xs font-medium">{user.displayName}</span>
					<span className="truncate text-[11px] font-normal text-muted-foreground">
						{user.email}
					</span>
				</DropdownMenuLabel>
				<DropdownMenuSeparator />
				<DropdownMenuItem onSelect={() => navigate("/portfolio")}>
					<Wallet className="size-3.5" />
					Portfolio
				</DropdownMenuItem>
				<DropdownMenuItem onSelect={() => navigate("/settings")}>
					<Settings className="size-3.5" />
					Settings
				</DropdownMenuItem>
				<DropdownMenuItem onSelect={() => navigate("/setup")}>
					<UserRound className="size-3.5" />
					Account setup
				</DropdownMenuItem>
				<DropdownMenuSeparator />
				<DropdownMenuItem onSelect={() => void signOut()}>
					<LogOut className="size-3.5" />
					Sign out
				</DropdownMenuItem>
			</DropdownMenuContent>
		</DropdownMenu>
	);
}
