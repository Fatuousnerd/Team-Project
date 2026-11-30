import { Badge } from "@/components/ui/badge";
import { useMarketStore } from "@/lib/market/store";
import { cn } from "@/lib/utils";

const LABELS = {
	live: "Live feed",
	connecting: "Connecting",
	offline: "Offline",
} as const;

export function ConnectionPill({ className }: { className?: string }) {
	const connection = useMarketStore((state) => state.connection);
	const latency = useMarketStore((state) => state.latency);
	const live = connection === "live";

	return (
		<Badge
			variant="outline"
			className={cn(
				"h-6 gap-1.5 border-border/80 px-2 text-[11px] font-normal text-muted-foreground",
				className,
			)}
		>
			<span className="relative flex size-1.5">
				{live ? (
					<span className="absolute inline-flex size-full animate-ping rounded-full bg-primary opacity-60" />
				) : null}
				<span
					className={cn(
						"relative inline-flex size-1.5 rounded-full",
						live
							? "bg-primary"
							: connection === "offline"
								? "bg-negative"
								: "bg-muted-foreground/60",
					)}
				/>
			</span>
			<span className="hidden sm:inline">{LABELS[connection]}</span>
			{live ? (
				<span className="num text-muted-foreground/70">{latency} ms</span>
			) : null}
		</Badge>
	);
}
