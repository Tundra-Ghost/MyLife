// Gym. Matches src-tauri/src/commands/gym.rs and modules/gym.rs.
import { invoke } from "@tauri-apps/api/core";

export interface Exercise {
  id: string;
  name: string;
  pattern: string;
  equipment: string[];
  muscles: string[];
  howto: string;
}

export interface GymProfile {
  id: string;
  name: string;
  equipment: string[];
}

export type Goal = "strength" | "muscle" | "general" | "fat_loss";
export type Experience = "new" | "some" | "experienced";

export interface Answers {
  goal: Goal;
  days_per_week: number;
  minutes: number;
  gym_profile_id: string;
  experience: Experience;
}

export interface Slot {
  pattern: string;
  sets: number;
  reps: number;
  exercise_id?: string;
}

export interface Template {
  id: string;
  name: string;
  slots: Slot[];
}

export interface PlanData {
  answers: Answers;
  weekdays: number[];
  time: string;
  drive_minutes: number;
  templates: Template[];
  minimum: Template;
  phase0_until: string;
  last_checkin_on: string | null;
}

export interface Plan {
  id: string;
  data: PlanData;
  created_at: string;
}

export interface SetRow {
  id: string;
  set_no: number;
  weight_lb: number | null;
  reps: number | null;
}

export interface WorkoutExercise {
  exercise: Exercise;
  slot_index: number;
  sets: number;
  reps: number;
  suggested_weight: number | null;
  went_up: boolean;
  last: { date: string; sets: SetRow[] } | null;
  logged: SetRow[];
}

export interface Workout {
  id: string;
  gym_profile_id: string | null;
  gym_name: string;
  template_id: string | null;
  template_name: string;
  started_at: string;
  ended_at: string | null;
  is_minimum: boolean;
  exercises: WorkoutExercise[];
}

export interface GymBoard {
  plan: Plan | null;
  profiles: GymProfile[];
  active: Workout | null;
  next_template: Template | null;
  phase0: boolean;
  streak: number;
  ask_missed: boolean;
  missed: number;
  checkin_due: boolean;
  today_is_gym_day: boolean;
  worked_out_today: boolean;
  recent: { id: string; date: string; name: string; gym_name: string; is_minimum: boolean; sets: number }[];
}

export interface GymStats {
  attendance: { week: string; done: number; planned: number }[];
  exercises: Exercise[];
}

export const EQUIPMENT: { id: string; label: string }[] = [
  { id: "barbell", label: "Barbells" },
  { id: "rack", label: "Squat rack" },
  { id: "bench", label: "Benches" },
  { id: "dumbbell", label: "Dumbbells" },
  { id: "smith", label: "Smith machine" },
  { id: "machine", label: "Weight machines" },
  { id: "cable", label: "Cable station" },
];

export const gymApi = {
  board: () => invoke<GymBoard>("gym_board"),
  library: () => invoke<Exercise[]>("gym_library"),
  createPlan: (answers: Answers) => invoke<Plan>("gym_create_plan", { answers }),
  setSchedule: (schedule: { weekdays: number[]; time: string; drive_minutes: number }) => invoke<Plan>("gym_set_schedule", { schedule }),
  swap: (templateId: string, slotIndex: number, exerciseId: string | null) =>
    invoke<Plan>("gym_swap", { templateId, slotIndex, exerciseId }),
  saveProfile: (id: string | null, name: string, equipment: string[]) => invoke<GymProfile>("gym_save_profile", { id, name, equipment }),
  start: (gymProfileId: string, kind: "full" | "minimum" | "check_in") => invoke<Workout>("gym_start", { gymProfileId, kind }),
  logSet: (workoutId: string, exerciseId: string, weightLb: number | null, reps: number | null) =>
    invoke<Workout>("gym_log_set", { workoutId, exerciseId, weightLb, reps }),
  deleteSet: (workoutId: string, setId: string) => invoke<Workout>("gym_delete_set", { workoutId, setId }),
  finish: (workoutId: string) => invoke<Workout>("gym_finish", { workoutId }),
  discard: (workoutId: string) => invoke<void>("gym_discard", { workoutId }),
  answerMissed: (reason: string) => invoke<void>("gym_answer_missed", { reason }),
  checkin: (good: string, bad: string) => invoke<void>("gym_checkin", { good, bad }),
  stats: () => invoke<GymStats>("gym_stats"),
  liftHistory: (exerciseId: string) => invoke<{ date: string; top_weight: number }[]>("gym_lift_history", { exerciseId }),
};
