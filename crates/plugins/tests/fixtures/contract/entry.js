// @ts-check
import { View } from "gpui-kit";
import { run } from "./logic.js";

export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(() => run(cx));
  }

  render() {
    return "";
  }
}
