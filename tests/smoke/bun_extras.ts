import { mock, jest } from "bun:test";
import greet, { name, shout } from "./lib/greet";

console.log("before:", greet(), name, shout("a"));
mock.module("./lib/greet", () => ({ default: () => "hello from mock", name: "mocked", shout: (s: string) => s + "!" }));
console.log("after:", greet(), name, shout("a"));

console.log("wyhash:", Bun.hash("").toString(), Bun.hash("hello world").toString(), Bun.hash("q".repeat(200)).toString(), Bun.hash("abc", 12345).toString());

jest.useFakeTimers();
const log: string[] = [];
setTimeout(() => log.push("t100"), 100);
setTimeout(() => log.push("t50"), 50);
const iv = setInterval(() => log.push("iv"), 30);
jest.advanceTimersByTime(95);
console.log(log.join(","), jest.getTimerCount());
clearInterval(iv);
jest.runAllTimers();
console.log(log.join(","), jest.getTimerCount());
jest.setSystemTime(new Date("2020-01-02T03:04:05Z"));
console.log(new Date().toISOString(), Date.now());
jest.advanceTimersByTime(1000);
console.log(new Date().toISOString());
jest.useRealTimers();
console.log("real:", Date.now() > 1.6e12);
