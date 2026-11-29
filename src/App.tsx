import "./styles/global.css";
import GitizenView from "./pages/GitizenView/GitizenView";
import { AppProvider } from "./context/AppProvider";

/** The whole window: the main view inside the app state providers. */
export default function App(): React.JSX.Element {
  return (
    <AppProvider>
      <GitizenView />
    </AppProvider>
  );
}
