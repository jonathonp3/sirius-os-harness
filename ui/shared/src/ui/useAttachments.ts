import { useState } from "react";
import type { Dispatch, SetStateAction } from "react";

export function useAttachments({
  setError,
  setFilesOpen,
}: {
  setError: Dispatch<SetStateAction<string>>;
  setFilesOpen: Dispatch<SetStateAction<boolean>>;
}) {
  const [attachments, setAttachments] = useState<{ name: string; content: string }[]>([]);
  const [images, setImages] = useState<{ name: string; data: string }[]>([]);

  function addAttachment(name: string, content: string) {
    if (attachments.length >= 4) {
      setError("At most four text attachments per message.");
      return;
    }
    if (content.length > 200_000) {
      setError("Attachment is too large (200 KB text limit).");
      return;
    }
    setAttachments((current) => [...current, { name, content }]);
    setFilesOpen(false);
  }

  function handleImages(files: FileList | null) {
    if (!files) return;
    for (const file of Array.from(files).slice(0, 4 - images.length)) {
      if (!file.type.startsWith("image/")) continue;
      if (file.size > 8 * 1024 * 1024) {
        setError("Image is too large (8 MB limit).");
        continue;
      }
      const reader = new FileReader();
      reader.onload = () => setImages((current) => [...current, { name: file.name, data: String(reader.result) }]);
      reader.readAsDataURL(file);
    }
  }

  async function handleFiles(files: FileList | null) {
    if (!files) return;
    for (const file of Array.from(files).slice(0, 4)) {
      const content = await file.text();
      addAttachment(file.name, content);
    }
  }

  return { attachments, setAttachments, images, setImages, addAttachment, handleFiles, handleImages };
}
