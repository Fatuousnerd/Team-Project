import "./App.css";
import { useEffect } from "react";
import { RouterProvider } from "react-router";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useTheme } from "@/hooks/useTheme";
import { useMarketStore } from "@/lib/market/store";
import { router } from "@/lib/router";

function App() {
	const { theme } = useTheme();
	const authReady = useMarketStore((state) => state.authReady);
	const bootstrapAuth = useMarketStore((state) => state.bootstrapAuth);

	useEffect(() => {
		void bootstrapAuth();
	}, [bootstrapAuth]);

	if (!authReady) {
		return (
			<div className="flex min-h-svh items-center justify-center bg-background">
				<div className="flex flex-col items-center gap-4">
					<div className="flex size-11 items-center justify-center rounded-xl bg-primary text-primary-foreground">
						<span className="num text-lg font-semibold">M</span>
					</div>
					<div className="flex flex-col items-center gap-1">
						<span className="text-sm font-medium">Meridian</span>
						<span className="text-xs text-muted-foreground">
							Connecting to the local desk…
						</span>
					</div>
					<span className="h-1 w-24 overflow-hidden rounded-full bg-muted">
						<span className="block h-full w-1/2 animate-pulse rounded-full bg-primary" />
					</span>
				</div>
			</div>
		);
	}

	return (
		<TooltipProvider delayDuration={250}>
			<RouterProvider router={router} />
			<Toaster
				theme={theme}
				position="bottom-right"
				closeButton
				toastOptions={{ classNames: { toast: "num" } }}
			/>
		</TooltipProvider>
	);
}

export default App;
