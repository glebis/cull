// One entry per committed edit. Pointer gestures replace their own last frame.
export class EditHistory<T> {
    private states:T[];
    private index=0;
    private active?:number;
    constructor(initial:T,private equal:(a:T,b:T)=>boolean){
        this.states=[initial];
    }
    get canUndo(){return this.index>0}
    get canRedo(){return this.index+1<this.states.length}
    branch(){this.states.splice(this.index+1)}
    record(next:T,gesture?:number){
        if(this.equal(this.states[this.index],next))return false;
        if(gesture!==undefined&&gesture===this.active){
            this.states[this.index]=next;
            if(this.equal(this.states[this.index-1],next)){
                this.states.pop();this.index--;this.active=undefined;
            }
            return true;
        }
        this.active=gesture;
        this.states.splice(++this.index,Infinity,next);
        if(this.states.length>51){this.states.shift();this.index--}
        return true;
    }
    step(redo:boolean){
        this.active=undefined;
        if(redo?!this.canRedo:!this.canUndo)return;
        this.index+=redo?1:-1;
        return this.states[this.index];
    }
}
