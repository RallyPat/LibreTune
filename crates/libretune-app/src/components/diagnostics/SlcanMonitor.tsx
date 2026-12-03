import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { save } from "@tauri-apps/plugin-dialog";
import { Button } from "../common/Button";

type Frame = {
  timestampMs: number;
  id: string;
  extended: boolean;
  remote: boolean;
  data: string;
};
type Port = { name: string };

export function SlcanMonitor() {
  const [ports, setPorts] = useState<Port[]>([]);
  const [port, setPort] = useState("");
  const [baud, setBaud] = useState(115200);
  const [rate, setRate] = useState("500");
  const [running, setRunning] = useState(false);
  const [frames, setFrames] = useState<Frame[]>([]);
  const [error, setError] = useState("");

  useEffect(() => {
    void invoke<Port[]>("get_serial_ports_detailed", { probe: false })
      .then((available) => {
        setPorts(available);
        if (available[0]) setPort(available[0].name);
      })
      .catch((err) => setError(String(err)));
    const unlisten = listen<Frame>("slcan:frame", (event) => {
      setFrames((current) => [...current, event.payload].slice(-10000));
    });
    return () => {
      void unlisten.then((dispose) => dispose());
    };
  }, []);

  const start = async () => {
    try {
      setError("");
      await invoke("slcan_start", { port, baudRate: baud, bitrate: rate });
      setFrames([]);
      setRunning(true);
    } catch (err) {
      setError(String(err));
    }
  };

  const stop = async () => {
    try {
      await invoke("slcan_stop");
      setRunning(false);
    } catch (err) {
      setError(String(err));
    }
  };

  const exportLog = async () => {
    try {
      const path = await save({
        title: "Save CAN capture",
        defaultPath: "can-traffic.txt",
        filters: [{ name: "Text log", extensions: ["txt"] }],
      });
      if (!path) return;
      const lines = [
        "Timestamp (ms)  ID        Format    Type      Data",
        ...frames.map((frame) => {
          const bytes = frame.data.match(/../g)?.join(" ") ?? "";
          const type = frame.remote ? "Remote" : "Data";
          const format = frame.extended ? "Extended" : "Standard";
          return `${String(frame.timestampMs).padStart(12)}  ${frame.id.padStart(8, "0")}  ${format.padEnd(8)}  ${type.padEnd(8)}  ${bytes}`;
        }),
      ];
      await invoke("write_text_file", { path, contents: `${lines.join("\n")}\n` });
    } catch (err) {
      setError(String(err));
    }
  };

  return (
    <section style={{ padding: 20, display: "flex", flexDirection: "column", height: "100%", gap: 12 }}>
      <h2>CAN Traffic Monitor (SLCAN)</h2>
      <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
        <select aria-label="Serial port" value={port} onChange={(event) => setPort(event.target.value)} disabled={running}>
          {ports.map((entry) => <option key={entry.name} value={entry.name}>{entry.name}</option>)}
        </select>
        <select aria-label="Serial baud rate" value={baud} onChange={(event) => setBaud(Number(event.target.value))} disabled={running}>
          {[9600, 38400, 57600, 115200, 230400, 460800].map((value) => <option key={value} value={value}>{value} baud</option>)}
        </select>
        <select aria-label="CAN bitrate" value={rate} onChange={(event) => setRate(event.target.value)} disabled={running}>
          {["10", "20", "50", "100", "125", "250", "500", "800", "1000"].map((value) => <option key={value} value={value}>{value} kbit/s</option>)}
        </select>
        <Button onClick={() => void (running ? stop() : start())} disabled={!port}>{running ? "Stop capture" : "Start capture"}</Button>
        <Button onClick={() => void exportLog()} disabled={!frames.length}>Save text log</Button>
        <Button onClick={() => setFrames([])}>Clear</Button>
        <span>{frames.length} frames</span>
      </div>
      {error && <p role="alert">{error}</p>}
      <div style={{ overflow: "auto", flex: 1, fontFamily: "monospace" }}>
        <table style={{ width: "100%", textAlign: "left" }}>
          <thead><tr><th>Time (ms)</th><th>ID</th><th>Format</th><th>Type</th><th>Data</th></tr></thead>
          <tbody>
            {frames.map((frame, index) => (
              <tr key={`${index}-${frame.timestampMs}`}>
                <td>{frame.timestampMs}</td><td>{frame.id}</td>
                <td>{frame.extended ? "Extended" : "Standard"}</td>
                <td>{frame.remote ? "Remote" : "Data"}</td>
                <td>{frame.data.match(/../g)?.join(" ")}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
