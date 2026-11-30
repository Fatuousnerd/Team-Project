import { createHashRouter, Navigate, Outlet, useLocation } from "react-router";
import AppShell from "@/layouts/AppShell";
import { useMarketStore } from "@/lib/market/store";
import Dashboard from "@/pages/Dashboard";
import Login from "@/pages/Login";
import Markets from "@/pages/Markets";
import NotFound from "@/pages/NotFound";
import Orders from "@/pages/Orders";
import Portfolio from "@/pages/Portfolio";
import Settings from "@/pages/Settings";
import Setup from "@/pages/Setup";
import Strategies from "@/pages/Strategies";
import SymbolPage from "@/pages/Symbol";

function AuthGate() {
	const user = useMarketStore((state) => state.user);
	const accounts = useMarketStore((state) => state.accounts);
	const location = useLocation();

	if (!user) {
		return <Navigate to="/login" replace />;
	}
	if (accounts.length === 0 && location.pathname !== "/setup") {
		return <Navigate to="/setup" replace />;
	}
	return <Outlet />;
}

export const router = createHashRouter([
	{ path: "/login", element: <Login /> },
	{ path: "/setup", element: <Setup /> },
	{
		element: <AuthGate />,
		children: [
			{
				path: "/",
				element: <AppShell />,
				children: [
					{ index: true, element: <Dashboard /> },
					{ path: "markets", element: <Markets /> },
					{ path: "markets/:symbol", element: <SymbolPage /> },
					{ path: "portfolio", element: <Portfolio /> },
					{ path: "orders", element: <Orders /> },
					{ path: "strategies", element: <Strategies /> },
					{ path: "settings", element: <Settings /> },
					{ path: "*", element: <NotFound /> },
				],
			},
		],
	},
]);
