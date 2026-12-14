import { ArrowLeft } from "lucide-solid";
import { t } from "../i18n";
import { useStore } from "../store";

export function BackLink() {
  const s = useStore();
  return (
    <button type="button" class="back-link" onClick={() => s.setSpace("inbox")}>
      <ArrowLeft size={16} />{t("nav.back")}
    </button>
  );
}
