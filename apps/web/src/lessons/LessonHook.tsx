export function LessonHook({ project }: { project: string }) {
  const href = `/lessons?project=${encodeURIComponent(project)}`;
  return (
    <a className="pill" href={href} data-lesson-hook="">
      Lessons
    </a>
  );
}
