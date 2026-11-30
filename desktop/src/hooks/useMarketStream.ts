import { useEffect } from "react";
import { startMarketStream } from "@/lib/market/store";

/**
 * Connects the UI to the trading engine once and keeps it subscribed for the
 * lifetime of the app shell. Snapshots arrive over the WebSocket feed and are
 * applied to the market store.
 */
export function useMarketStream() {
	useEffect(() => {
		startMarketStream();
	}, []);
}
