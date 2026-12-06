import type { Person, PetGroup } from "../types";
import { AssetThumb } from "./AssetThumb";
import { PeopleGrid } from "./PeopleGrid";

/**
 * People & Pets: face clusters you can name and merge, then pets by kind.
 * Vision can't tell one cat from another, so pets group by species.
 */
export function PeoplePets({
  people,
  pets,
  onPerson,
  onPet,
  onMerge,
  onRename,
}: {
  people: Person[] | null;
  pets: PetGroup[] | null;
  onPerson: (p: Person) => void;
  onPet: (g: PetGroup) => void;
  onMerge: (source: number, target: number) => void;
  onRename: (clusterId: number, name: string) => void;
}) {
  return (
    <div className="pp-scroll">
      <section className="pp-section">
        <PeopleGrid
          people={people}
          onFocusPerson={({ clusterId }) => {
            const p = people?.find((x) => x.clusterId === clusterId);
            if (p) onPerson(p);
          }}
          onMerge={onMerge}
          onRename={onRename}
        />
      </section>

      {pets && pets.length > 0 && (
        <section className="pp-section">
          <h2 className="pp-heading">Pets</h2>
          <div className="people-grid">
            {pets.map((g) => (
              <button key={g.key} className="people-card" onClick={() => onPet(g)}>
                <span className="face-thumb">
                  <AssetThumb path={g.path} kind="image" size={256} />
                </span>
                <span className="people-card-name">{g.label}</span>
                <span className="people-card-count">
                  {g.count.toLocaleString()} {g.count === 1 ? "photo" : "photos"}
                </span>
              </button>
            ))}
          </div>
        </section>
      )}
    </div>
  );
}
